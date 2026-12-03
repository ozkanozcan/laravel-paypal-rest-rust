//! Typed errors, mirroring the PHP package's `PayPalApiException`.

use serde_json::Value;

/// Result type used across the crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong while talking to PayPal.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// PayPal answered with a status of 400 or above (`PayPalApiException`).
    ///
    /// Boxed to keep `Result` small; use [`Error::api`] to read it.
    #[error(transparent)]
    Api(Box<ApiError>),
    /// The request never produced a PayPal answer (connection refused, timeout, TLS).
    #[error("PayPal request failed: {0}")]
    Transport(#[from] TransportError),
    /// PayPal answered with a success status but a body that could not be decoded.
    #[error("Invalid PayPal response: {0}")]
    Decode(String),
    /// The client or a builder is not configured correctly (missing credentials, unsupported currency).
    #[error("Invalid PayPal configuration: {0}")]
    Config(String),
    /// An argument was rejected before PayPal was called (invalid interval, QR size, evidence file).
    #[error("{0}")]
    InvalidArgument(String),
}

impl From<ApiError> for Error {
    fn from(error: ApiError) -> Self {
        Self::Api(Box::new(error))
    }
}

impl Error {
    /// The API error when this is one.
    #[must_use]
    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Self::Api(error) => Some(error),
            _ => None,
        }
    }

    /// The HTTP status of a failed response, `0` when no response was received (like `getHttpStatus()`).
    #[must_use]
    pub fn http_status(&self) -> u16 {
        self.api().map_or(0, ApiError::status)
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::InvalidArgument(message.into())
    }
}

/// An error answered by the PayPal REST API.
///
/// PayPal's error bodies carry a `name` (such as `INVALID_REQUEST` or `RESOURCE_NOT_FOUND`), a
/// `message`, a `debug_id` to quote to PayPal support, and `details`. OAuth errors use `error` and
/// `error_description` instead; they are mapped to `name` and `message`.
///
/// See <https://developer.paypal.com/api/rest/responses/>.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("PayPal API error [{status}] {name}: {message}{}", debug_id.as_deref().map(|id| format!(" (debug_id {id})")).unwrap_or_default())]
pub struct ApiError {
    status: u16,
    name: String,
    message: String,
    debug_id: Option<String>,
    raw: Value,
}

impl ApiError {
    /// Build an error from a status and the raw response body.
    ///
    /// `header_debug_id` is the `PayPal-Debug-Id` response header, used when the body has none.
    #[must_use]
    pub fn from_response(status: u16, body: &[u8], header_debug_id: Option<&str>) -> Self {
        let raw = serde_json::from_slice::<Value>(body)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(body).into_owned()));

        let text = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_owned);

        let name = text("name")
            .or_else(|| text("error"))
            .unwrap_or_else(|| format!("HTTP_{status}"));
        let message = text("message")
            .or_else(|| text("error_description"))
            .or_else(|| raw.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
            .unwrap_or_else(|| "PayPal returned an error without a message".to_owned());
        let debug_id = text("debug_id").or_else(|| header_debug_id.map(str::to_owned));

        Self {
            status,
            name,
            message,
            debug_id,
            raw,
        }
    }

    /// The HTTP status (400, 401, 404, 422, 500 ...).
    #[must_use]
    pub fn status(&self) -> u16 {
        self.status
    }

    /// PayPal's error name, for example `UNPROCESSABLE_ENTITY`, or the OAuth `error`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// PayPal's human-readable message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The `debug_id` to give PayPal support, from the body or the `PayPal-Debug-Id` header.
    #[must_use]
    pub fn debug_id(&self) -> Option<&str> {
        self.debug_id.as_deref()
    }

    /// The `details` array, empty when PayPal sent none.
    #[must_use]
    pub fn details(&self) -> &[Value] {
        self.raw
            .get("details")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }

    /// The first detail's `issue`, such as `INSTRUMENT_DECLINED`.
    #[must_use]
    pub fn issue(&self) -> Option<&str> {
        self.details().first()?.get("issue")?.as_str()
    }

    /// The `information_link` from `links`, or a top-level `information_link`.
    #[must_use]
    pub fn information_link(&self) -> Option<&str> {
        if let Some(link) = self.raw.get("information_link").and_then(Value::as_str) {
            return Some(link);
        }

        self.raw
            .get("links")?
            .as_array()?
            .iter()
            .find(|link| link.get("rel").and_then(Value::as_str) == Some("information_link"))?
            .get("href")?
            .as_str()
    }

    /// The raw error payload: the decoded JSON body, or a JSON string for non-JSON bodies
    /// (`getPayPalError()`).
    #[must_use]
    pub fn raw(&self) -> &Value {
        &self.raw
    }

    /// HTTP 401: invalid or expired credentials or access token.
    #[must_use]
    pub fn is_unauthorized(&self) -> bool {
        self.status == 401
    }

    /// HTTP 404 / `RESOURCE_NOT_FOUND`.
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        self.status == 404
    }

    /// HTTP 422: the request was valid but PayPal refused the business action.
    #[must_use]
    pub fn is_unprocessable(&self) -> bool {
        self.status == 422
    }

    /// HTTP 429: rate limited.
    #[must_use]
    pub fn is_rate_limit(&self) -> bool {
        self.status == 429
    }
}

/// The kind of a [`TransportError`], which decides whether a retry is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportErrorKind {
    /// No connection was made, so the request never reached PayPal. Always safe to retry.
    Connect,
    /// The request timed out; it may have reached PayPal.
    Timeout,
    /// Anything else (TLS, body, protocol).
    Other,
}

/// A failure below HTTP: no response was received.
///
/// The message never contains the request URL, headers or body, so credentials cannot leak
/// through it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct TransportError {
    kind: TransportErrorKind,
    message: String,
}

impl TransportError {
    /// Create a transport error.
    #[must_use]
    pub fn new(kind: TransportErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// The error kind.
    #[must_use]
    pub fn kind(&self) -> TransportErrorKind {
        self.kind
    }
}

impl From<reqwest::Error> for TransportError {
    fn from(error: reqwest::Error) -> Self {
        let kind = if error.is_connect() {
            TransportErrorKind::Connect
        } else if error.is_timeout() {
            TransportErrorKind::Timeout
        } else {
            TransportErrorKind::Other
        };

        Self::new(kind, error.without_url().to_string())
    }
}
