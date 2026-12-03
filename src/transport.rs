//! The HTTP layer under [`PayPalClient`](crate::PayPalClient), replaceable like the PHP
//! package's PSR-18 `setClient()`.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Once;

use crate::config::PayPalConfig;
use crate::error::{Error, Result, TransportError};

/// A boxed future, used so [`Transport`] stays object safe.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One part of a `multipart/form-data` body.
#[derive(Clone, PartialEq, Eq)]
pub struct MultipartPart {
    /// The form field name.
    pub name: String,
    /// The file name, for file parts.
    pub file_name: Option<String>,
    /// The part's content type.
    pub content_type: String,
    /// The part's bytes.
    pub data: Vec<u8>,
}

impl fmt::Debug for MultipartPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MultipartPart")
            .field("name", &self.name)
            .field("file_name", &self.file_name)
            .field("content_type", &self.content_type)
            .field("bytes", &self.data.len())
            .finish()
    }
}

/// A request body.
#[derive(Clone, PartialEq, Eq, Default)]
pub enum Body {
    /// No body.
    #[default]
    Empty,
    /// A JSON document, sent byte for byte with `Content-Type: application/json`.
    Json(Vec<u8>),
    /// An `application/x-www-form-urlencoded` body.
    Form(String),
    /// A `multipart/form-data` body.
    Multipart(Vec<MultipartPart>),
}

impl Body {
    /// The body as UTF-8 text when it is JSON or a form.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Json(bytes) => std::str::from_utf8(bytes).ok(),
            Self::Form(form) => Some(form),
            _ => None,
        }
    }

    /// The JSON body, decoded.
    #[must_use]
    pub fn json(&self) -> Option<serde_json::Value> {
        match self {
            Self::Json(bytes) => serde_json::from_slice(bytes).ok(),
            _ => None,
        }
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Empty"),
            Self::Json(bytes) => write!(f, "Json({} bytes)", bytes.len()),
            Self::Form(_) => f.write_str("Form(<redacted>)"),
            Self::Multipart(parts) => f.debug_tuple("Multipart").field(parts).finish(),
        }
    }
}

/// An outgoing HTTP request.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// `GET`, `POST`, `PATCH`, `PUT` or `DELETE`.
    pub method: String,
    /// The absolute URL, query included.
    pub url: String,
    /// Header names and values. `Authorization` is among them.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Body,
}

impl HttpRequest {
    /// The first header with this name (case-insensitive).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The URL path without the host and the query.
    #[must_use]
    pub fn path(&self) -> &str {
        let without_scheme = self.url.split_once("://").map_or(self.url.as_str(), |(_, rest)| rest);
        let path = without_scheme.find('/').map_or("/", |index| &without_scheme[index..]);

        path.split('?').next().unwrap_or(path)
    }

    /// The raw query string, without `?`.
    #[must_use]
    pub fn query(&self) -> Option<&str> {
        self.url.split_once('?').map(|(_, query)| query)
    }
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(key, value)| {
                if key.eq_ignore_ascii_case("authorization") {
                    (key.as_str(), "<redacted>")
                } else {
                    (key.as_str(), value.as_str())
                }
            })
            .collect();

        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body", &self.body)
            .finish()
    }
}

/// An HTTP response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// The status code.
    pub status: u16,
    /// Header names (lower case) and values.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// A response with a JSON body.
    #[must_use]
    pub fn json(status: u16, body: &serde_json::Value) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: body.to_string().into_bytes(),
        }
    }

    /// A response with no body, such as `204 No Content`.
    #[must_use]
    pub fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    /// The first header with this name (case-insensitive).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Sends HTTP requests. Implement it to plug in another HTTP stack; [`ReqwestTransport`] is the
/// default and [`MockTransport`](crate::testing::MockTransport) records requests in tests.
pub trait Transport: Send + Sync + 'static {
    /// Send one request. Retries, authentication and error mapping happen above this layer.
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, std::result::Result<HttpResponse, TransportError>>;
}

/// The default transport, built on `reqwest` with rustls (the same stack as Laravel Rust).
///
/// Redirects are never followed, so a certificate URL cannot be redirected off PayPal's hosts.
#[derive(Clone)]
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl fmt::Debug for ReqwestTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReqwestTransport").finish_non_exhaustive()
    }
}

impl ReqwestTransport {
    /// Build a transport with the configured timeouts and TLS validation.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the HTTP client cannot be built.
    pub fn new(config: &PayPalConfig) -> Result<Self> {
        install_tls_provider();

        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .connect_timeout(config.connect_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .tls_danger_accept_invalid_certs(!config.validate_ssl)
            .build()
            .map_err(|error| Error::Config(error.without_url().to_string()))?;

        Ok(Self { client })
    }

    /// Use an existing `reqwest` client (it should not follow redirects).
    #[must_use]
    pub fn from_client(client: reqwest::Client) -> Self {
        install_tls_provider();

        Self { client }
    }

    async fn execute(&self, request: HttpRequest) -> std::result::Result<HttpResponse, TransportError> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| TransportError::new(crate::error::TransportErrorKind::Other, "invalid HTTP method"))?;

        let mut builder = self.client.request(method, &request.url);
        let has_content_type = request.header("content-type").is_some();
        let multipart = matches!(request.body, Body::Multipart(_));

        for (name, value) in &request.headers {
            // The multipart boundary is set by reqwest; a manual Content-Type would break it.
            if multipart && name.eq_ignore_ascii_case("content-type") {
                continue;
            }

            builder = builder.header(name, value);
        }

        builder = match request.body {
            Body::Empty => builder,
            Body::Json(bytes) if has_content_type => builder.body(bytes),
            Body::Json(bytes) => builder.header("content-type", "application/json").body(bytes),
            Body::Form(form) if has_content_type => builder.body(form),
            Body::Form(form) => builder
                .header("content-type", "application/x-www-form-urlencoded")
                .body(form),
            Body::Multipart(parts) => {
                let mut form = reqwest::multipart::Form::new();

                for part in parts {
                    let mut item = reqwest::multipart::Part::bytes(part.data)
                        .mime_str(&part.content_type)
                        .map_err(TransportError::from)?;

                    if let Some(file_name) = part.file_name {
                        item = item.file_name(file_name);
                    }

                    form = form.part(part.name, item);
                }

                builder.multipart(form)
            }
        };

        let response = builder.send().await?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned())))
            .collect();
        let body = response.bytes().await?.to_vec();

        Ok(HttpResponse { status, headers, body })
    }
}

impl Transport for ReqwestTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, std::result::Result<HttpResponse, TransportError>> {
        Box::pin(self.execute(request))
    }
}

fn install_tls_provider() {
    static INSTALL: Once = Once::new();

    // reqwest is built without a crypto provider and panics building any client without one, so
    // install ring as the process default unless the application already installed one.
    INSTALL.call_once(|| {
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            // ring is the provider Laravel Rust itself installs.
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
        }
    });
}
