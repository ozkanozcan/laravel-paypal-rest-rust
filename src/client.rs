//! The PayPal REST client: configuration, OAuth2 token caching, retries and request plumbing.

#[cfg(feature = "local-verify")]
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{PayPalConfig, validate_currency};
use crate::error::{ApiError, Error, Result};
use crate::retry::RetryPolicy;
use crate::transport::{Body, BoxFuture, HttpRequest, HttpResponse, ReqwestTransport, Transport};

/// Tokens are refreshed this long before PayPal says they expire.
const TOKEN_EXPIRY_MARGIN: Duration = Duration::from_secs(60);

/// The header carrying the idempotency key.
pub const REQUEST_ID_HEADER: &str = "PayPal-Request-Id";
/// The header carrying the partner attribution id (BN code).
pub const PARTNER_ATTRIBUTION_HEADER: &str = "PayPal-Partner-Attribution-Id";

/// An OAuth2 access token, from `POST /v1/oauth2/token`.
///
/// See <https://developer.paypal.com/api/rest/authentication/>.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessToken {
    /// The bearer token. Never printed by `Debug`.
    pub access_token: String,
    /// Always `Bearer`.
    #[serde(default = "bearer")]
    pub token_type: String,
    /// The app id PayPal associates with the credentials.
    #[serde(default)]
    pub app_id: Option<String>,
    /// Lifetime in seconds.
    #[serde(default)]
    pub expires_in: Option<u64>,
    /// Granted scopes, space separated.
    #[serde(default)]
    pub scope: Option<String>,
    /// The response nonce.
    #[serde(default)]
    pub nonce: Option<String>,
}

fn bearer() -> String {
    "Bearer".to_owned()
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessToken")
            .field("access_token", &"<redacted>")
            .field("token_type", &self.token_type)
            .field("app_id", &self.app_id)
            .field("expires_in", &self.expires_in)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct CachedToken {
    token: AccessToken,
    expires_at: Option<Instant>,
    /// Fetched by the client (so it may be refreshed on a 401), not set by hand.
    fetched: bool,
}

impl CachedToken {
    fn is_fresh(&self) -> bool {
        self.expires_at.is_none_or(|at| Instant::now() < at)
    }
}

struct Inner {
    config: PayPalConfig,
    base_url: String,
    transport: Arc<dyn Transport>,
    retry: RetryPolicy,
    token: Mutex<Option<CachedToken>>,
    refresh: tokio::sync::Mutex<()>,
    #[cfg(feature = "local-verify")]
    certs: Mutex<HashMap<String, String>>,
}

/// Per-handle request settings: the PHP setters (`setCurrency`, `setPageSize`,
/// `setCurrentPage`, `showTotals`, `setRequestHeader`, `withIdempotencyKey` ...) return a new
/// handle carrying them, so concurrent tasks never see each other's settings.
#[derive(Clone)]
pub(crate) struct Scope {
    pub(crate) currency: String,
    pub(crate) page: u32,
    pub(crate) page_size: u32,
    pub(crate) show_totals: bool,
    pub(crate) headers: Vec<(String, String)>,
}

/// An async PayPal REST API client, the counterpart of `Srmklive\PayPal\Services\PayPal`.
///
/// Cloning is cheap: clones share the HTTP connection pool, the cached access token and the
/// configuration. Settings such as the currency, paging or extra headers live on the handle;
/// the `with_*` methods return a new handle and leave the original unchanged.
///
/// ```no_run
/// # async fn run() -> laravel_paypal_rest::Result<()> {
/// use laravel_paypal_rest::{PayPalClient, PayPalConfig};
///
/// let paypal = PayPalClient::new(PayPalConfig::sandbox("client-id", "client-secret"))?;
/// let order = paypal.show_order_details("5O190127TN364715T", &[]).await?;
/// println!("{}", order.status.unwrap_or_default());
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct PayPalClient {
    inner: Arc<Inner>,
    pub(crate) scope: Scope,
}

impl fmt::Debug for PayPalClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PayPalClient")
            .field("config", &self.inner.config)
            .field("currency", &self.scope.currency)
            .finish_non_exhaustive()
    }
}

/// Builds a [`PayPalClient`] with a custom transport or retry policy.
#[derive(Clone)]
pub struct PayPalClientBuilder {
    config: PayPalConfig,
    transport: Option<Arc<dyn Transport>>,
    retry: Option<RetryPolicy>,
    validate: bool,
}

impl fmt::Debug for PayPalClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PayPalClientBuilder")
            .field("config", &self.config)
            .field("retry", &self.retry)
            .finish_non_exhaustive()
    }
}

impl PayPalClientBuilder {
    /// Use another transport (the PSR-18 `setClient()` equivalent).
    #[must_use]
    pub fn transport(mut self, transport: impl Transport) -> Self {
        self.transport = Some(Arc::new(transport));
        self
    }

    /// Use a shared transport.
    #[must_use]
    pub fn shared_transport(mut self, transport: Arc<dyn Transport>) -> Self {
        self.transport = Some(transport);
        self
    }

    /// Override the retry policy (default: [`RetryPolicy::new`] with `max_retries`).
    #[must_use]
    pub fn retry_policy(mut self, policy: RetryPolicy) -> Self {
        self.retry = Some(policy);
        self
    }

    /// Skip the credential check, for clients that only ever use a token set by hand.
    #[must_use]
    pub fn without_credential_check(mut self) -> Self {
        self.validate = false;
        self
    }

    /// Build the client.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] for missing credentials, an unsupported currency, or when the HTTP
    /// client cannot be built.
    pub fn build(self) -> Result<PayPalClient> {
        if self.validate {
            self.config.validate()?;
        }

        let currency = validate_currency(&self.config.currency)?;
        let transport = match self.transport {
            Some(transport) => transport,
            None => Arc::new(ReqwestTransport::new(&self.config)?),
        };
        let retry = self.retry.unwrap_or_else(|| RetryPolicy::new(self.config.max_retries));

        Ok(PayPalClient {
            scope: Scope {
                currency,
                page: 1,
                page_size: 20,
                show_totals: true,
                headers: Vec::new(),
            },
            inner: Arc::new(Inner {
                base_url: self.config.base_url(),
                config: self.config,
                transport,
                retry,
                token: Mutex::new(None),
                refresh: tokio::sync::Mutex::new(()),
                #[cfg(feature = "local-verify")]
                certs: Mutex::new(HashMap::new()),
            }),
        })
    }
}

/// How a request authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Auth {
    Bearer,
    Basic,
}

/// A request before authentication and retries.
#[derive(Debug, Clone)]
pub(crate) struct ApiRequest {
    pub(crate) method: &'static str,
    /// A path like `v2/checkout/orders`, or an absolute URL.
    pub(crate) path: String,
    pub(crate) query: Vec<(String, String)>,
    pub(crate) body: Body,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) auth: Auth,
}

impl ApiRequest {
    pub(crate) fn new(method: &'static str, path: impl Into<String>) -> Self {
        Self {
            method,
            path: path.into(),
            query: Vec::new(),
            body: Body::Empty,
            headers: Vec::new(),
            auth: Auth::Bearer,
        }
    }

    pub(crate) fn get(path: impl Into<String>) -> Self {
        Self::new("GET", path)
    }

    pub(crate) fn post(path: impl Into<String>) -> Self {
        Self::new("POST", path)
    }

    pub(crate) fn patch(path: impl Into<String>) -> Self {
        Self::new("PATCH", path)
    }

    pub(crate) fn put(path: impl Into<String>) -> Self {
        Self::new("PUT", path)
    }

    pub(crate) fn delete(path: impl Into<String>) -> Self {
        Self::new("DELETE", path)
    }

    /// Attach a JSON body.
    pub(crate) fn json(mut self, body: &impl Serialize) -> Result<Self> {
        self.body = Body::Json(serde_json::to_vec(body).map_err(|error| Error::invalid(error.to_string()))?);
        Ok(self)
    }

    /// Attach an empty JSON object body (`{}`), for endpoints that require one.
    pub(crate) fn empty_object(mut self) -> Self {
        self.body = Body::Json(b"{}".to_vec());
        self
    }

    pub(crate) fn query(mut self, key: &str, value: impl ToString) -> Self {
        self.query.push((key.to_owned(), value.to_string()));
        self
    }

    pub(crate) fn query_opt(self, key: &str, value: Option<impl ToString>) -> Self {
        match value {
            Some(value) => self.query(key, value),
            None => self,
        }
    }

    pub(crate) fn header(mut self, key: &str, value: impl Into<String>) -> Self {
        self.headers.push((key.to_owned(), value.into()));
        self
    }
}

impl PayPalClient {
    /// Build a client with the default `reqwest` transport.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the active mode has no client id or secret, the currency is not
    /// supported, or the HTTP client cannot be built.
    pub fn new(config: PayPalConfig) -> Result<Self> {
        Self::builder(config).build()
    }

    /// Start a builder for a custom transport or retry policy.
    #[must_use]
    pub fn builder(config: PayPalConfig) -> PayPalClientBuilder {
        PayPalClientBuilder {
            config,
            transport: None,
            retry: None,
            validate: true,
        }
    }

    /// The configuration.
    #[must_use]
    pub fn config(&self) -> &PayPalConfig {
        &self.inner.config
    }

    /// The API base URL in use.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.inner.base_url
    }

    /// The retry policy.
    #[must_use]
    pub fn retry_policy(&self) -> RetryPolicy {
        self.inner.retry
    }

    pub(crate) fn transport(&self) -> &dyn Transport {
        self.inner.transport.as_ref()
    }

    #[cfg(feature = "local-verify")]
    pub(crate) fn cert_cache(&self) -> &Mutex<HashMap<String, String>> {
        &self.inner.certs
    }

    // ----------------------------------------------------------------------------------------
    // Handle settings (the PHP setters).
    // ----------------------------------------------------------------------------------------

    /// The currency helpers use for amounts (`getCurrency()`).
    #[must_use]
    pub fn currency(&self) -> &str {
        &self.scope.currency
    }

    /// A handle using another currency (`setCurrency()`).
    ///
    /// # Errors
    ///
    /// [`Error::Config`] for a currency PayPal does not support.
    pub fn with_currency(&self, currency: &str) -> Result<Self> {
        let mut handle = self.clone();
        handle.scope.currency = validate_currency(currency)?;
        Ok(handle)
    }

    /// A handle with another page size for list calls (`setPageSize()`).
    #[must_use]
    pub fn with_page_size(&self, size: u32) -> Self {
        let mut handle = self.clone();
        handle.scope.page_size = size.max(1);
        handle
    }

    /// A handle with another page for list calls (`setCurrentPage()`).
    #[must_use]
    pub fn with_page(&self, page: u32) -> Self {
        let mut handle = self.clone();
        handle.scope.page = page.max(1);
        handle
    }

    /// A handle that asks list calls for totals or not (`showTotals()`).
    #[must_use]
    pub fn show_totals(&self, totals: bool) -> Self {
        let mut handle = self.clone();
        handle.scope.show_totals = totals;
        handle
    }

    /// The page size for list calls.
    #[must_use]
    pub fn page_size(&self) -> u32 {
        self.scope.page_size
    }

    /// The page for list calls.
    #[must_use]
    pub fn page(&self) -> u32 {
        self.scope.page
    }

    /// A handle that sends an extra header with every request (`setRequestHeader()`).
    ///
    /// Setting a header again replaces its value.
    #[must_use]
    pub fn with_header(&self, name: &str, value: impl Into<String>) -> Self {
        let mut handle = self.clone();
        handle.scope.headers.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        handle.scope.headers.push((name.to_owned(), value.into()));
        handle
    }

    /// A handle with several extra headers (`setRequestHeaders()`).
    #[must_use]
    pub fn with_headers<K: AsRef<str>, V: Into<String>>(&self, headers: impl IntoIterator<Item = (K, V)>) -> Self {
        headers.into_iter().fold(self.clone(), |handle, (name, value)| {
            handle.with_header(name.as_ref(), value)
        })
    }

    /// An extra header of this handle (`getRequestHeader()`).
    #[must_use]
    pub fn request_header(&self, name: &str) -> Option<&str> {
        self.scope
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// A handle sending `PayPal-Partner-Attribution-Id` (the BN code) with every request
    /// (`setPartnerAttributionId()`).
    #[must_use]
    pub fn with_partner_attribution_id(&self, id: impl Into<String>) -> Self {
        self.with_header(PARTNER_ATTRIBUTION_HEADER, id)
    }

    /// A handle sending a `PayPal-Request-Id` idempotency key (`withIdempotencyKey()`).
    ///
    /// `None` generates a UUID v4. PayPal deduplicates requests with the same key, which also
    /// makes `POST` and `PATCH` safe to retry. Use the returned handle for one logical call;
    /// every call through it sends the same key.
    #[must_use]
    pub fn with_idempotency_key(&self, key: Option<&str>) -> Self {
        let key = key.map_or_else(generate_idempotency_key, str::to_owned);

        self.with_header(REQUEST_ID_HEADER, key)
    }

    /// Whether this handle carries an idempotency key.
    #[must_use]
    pub fn has_idempotency_key(&self) -> bool {
        self.request_header(REQUEST_ID_HEADER).is_some()
    }

    // ----------------------------------------------------------------------------------------
    // Access tokens.
    // ----------------------------------------------------------------------------------------

    /// Request a new access token and cache it (`getAccessToken()`).
    ///
    /// Calls made through the client fetch and refresh tokens on their own; call this only to
    /// read the token or warm the cache.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when PayPal refuses the credentials (`invalid_client`).
    pub async fn get_access_token(&self) -> Result<AccessToken> {
        let _guard = self.inner.refresh.lock().await;

        self.fetch_token().await
    }

    async fn fetch_token(&self) -> Result<AccessToken> {
        let body = self
            .oauth_request(vec![("grant_type".to_owned(), "client_credentials".to_owned())])
            .await?;
        let mut token: AccessToken =
            serde_json::from_value(body).map_err(|error| Error::Decode(format!("access token: {error}")))?;

        if token.app_id.as_deref().is_none_or(str::is_empty) {
            let app_id = &self.inner.config.credentials().app_id;
            token.app_id = (!app_id.is_empty()).then(|| app_id.clone());
        }

        let expires_at = token
            .expires_in
            .map(|seconds| Instant::now() + Duration::from_secs(seconds).saturating_sub(TOKEN_EXPIRY_MARGIN));

        *self.inner.token.lock().unwrap_or_else(PoisonError::into_inner) = Some(CachedToken {
            token: token.clone(),
            expires_at,
            fetched: true,
        });

        Ok(token)
    }

    /// Use a token obtained elsewhere (`setAccessToken()`). It is never refreshed automatically.
    pub fn set_access_token(&self, access_token: impl Into<String>, token_type: impl Into<String>) {
        let token = AccessToken {
            access_token: access_token.into(),
            token_type: token_type.into(),
            app_id: None,
            expires_in: None,
            scope: None,
            nonce: None,
        };

        *self.inner.token.lock().unwrap_or_else(PoisonError::into_inner) = Some(CachedToken {
            token,
            expires_at: None,
            fetched: false,
        });
    }

    /// Forget the cached token, so the next call fetches a new one.
    pub fn forget_access_token(&self) {
        *self.inner.token.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The cached token, if any (fresh or not).
    #[must_use]
    pub fn cached_access_token(&self) -> Option<AccessToken> {
        self.inner
            .token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|cached| cached.token.clone())
    }

    /// The app id: from the last token response, else from the configuration.
    #[must_use]
    pub fn app_id(&self) -> String {
        self.cached_access_token()
            .and_then(|token| token.app_id)
            .unwrap_or_else(|| self.inner.config.credentials().app_id.clone())
    }

    fn cached_fresh(&self) -> Option<CachedToken> {
        self.inner
            .token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .filter(CachedToken::is_fresh)
    }

    /// A valid `Authorization` header value, fetching or refreshing the token when needed.
    async fn authorization(&self) -> Result<(String, bool)> {
        if let Some(cached) = self.cached_fresh() {
            return Ok((
                format!("{} {}", cached.token.token_type, cached.token.access_token),
                cached.fetched,
            ));
        }

        let _guard = self.inner.refresh.lock().await;

        // Another task may have refreshed while this one waited.
        if let Some(cached) = self.cached_fresh() {
            return Ok((
                format!("{} {}", cached.token.token_type, cached.token.access_token),
                cached.fetched,
            ));
        }

        let token = self.fetch_token().await?;

        Ok((format!("{} {}", token.token_type, token.access_token), true))
    }

    /// `POST /v1/oauth2/token` with Basic auth and the given form fields.
    ///
    /// Boxed because token fetching sits inside request execution.
    pub(crate) fn oauth_request(&self, form: Vec<(String, String)>) -> BoxFuture<'_, Result<Value>> {
        let mut request = ApiRequest::post("v1/oauth2/token");
        request.auth = Auth::Basic;
        request.body = Body::Form(encode_form(&form));

        Box::pin(self.json(request))
    }

    // ----------------------------------------------------------------------------------------
    // Request execution.
    // ----------------------------------------------------------------------------------------

    fn url(&self, request: &ApiRequest) -> String {
        let mut url = if request.path.starts_with("http://") || request.path.starts_with("https://") {
            request.path.clone()
        } else {
            format!("{}/{}", self.inner.base_url, request.path.trim_start_matches('/'))
        };

        if !request.query.is_empty() {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&encode_form(&request.query));
        }

        url
    }

    async fn build(&self, request: &ApiRequest) -> Result<(HttpRequest, bool)> {
        let mut headers: Vec<(String, String)> = vec![
            ("Accept".to_owned(), "application/json".to_owned()),
            ("Accept-Language".to_owned(), self.inner.config.locale.clone()),
        ];
        let mut refreshable = false;

        match request.auth {
            Auth::Bearer => {
                let (value, fetched) = self.authorization().await?;
                refreshable = fetched;
                headers.push(("Authorization".to_owned(), value));
            }
            Auth::Basic => {
                let credentials = self.inner.config.credentials();
                let encoded = base64::engine::general_purpose::STANDARD
                    .encode(format!("{}:{}", credentials.client_id, credentials.client_secret));
                headers.push(("Authorization".to_owned(), format!("Basic {encoded}")));
            }
        }

        for (name, value) in self.scope.headers.iter().chain(&request.headers) {
            headers.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
            headers.push((name.clone(), value.clone()));
        }

        Ok((
            HttpRequest {
                method: request.method.to_owned(),
                url: self.url(request),
                headers,
                body: request.body.clone(),
            },
            refreshable,
        ))
    }

    /// Send a request with authentication, retries and error mapping.
    pub(crate) async fn execute(&self, request: ApiRequest) -> Result<HttpResponse> {
        let has_request_id = self.request_header(REQUEST_ID_HEADER).is_some()
            || request
                .headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(REQUEST_ID_HEADER));
        let path = format!("/{}", request.path.trim_start_matches('/'));
        let safe = RetryPolicy::is_safe_to_retry(request.method, has_request_id, &path);
        let policy = self.inner.retry;
        let mut retries = 0;
        let mut refreshed = false;

        loop {
            let (http, refreshable) = self.build(&request).await?;

            match self.inner.transport.send(http).await {
                Err(error) => match policy.after_error(retries, safe, error.kind()) {
                    Some(delay) => {
                        tracing::debug!(retries, ?delay, "[LaravelPayPal] retrying after a transport error");
                        tokio::time::sleep(delay).await;
                        retries += 1;
                    }
                    None => return Err(error.into()),
                },
                Ok(response) if response.status < 400 => return Ok(response),
                Ok(response) => {
                    // An expired or revoked token: fetch a new one once and resend.
                    if response.status == 401 && request.auth == Auth::Bearer && refreshable && !refreshed {
                        refreshed = true;
                        self.forget_access_token();
                        continue;
                    }

                    match policy.after_status(retries, safe, response.status, response.header("retry-after")) {
                        Some(delay) => {
                            tracing::debug!(retries, status = response.status, ?delay, "[LaravelPayPal] retrying");
                            tokio::time::sleep(delay).await;
                            retries += 1;
                        }
                        None => {
                            return Err(ApiError::from_response(
                                response.status,
                                &response.body,
                                response.header("paypal-debug-id"),
                            )
                            .into());
                        }
                    }
                }
            }
        }
    }

    /// Send and decode a JSON body. An empty body decodes as `{}` (204 No Content).
    pub(crate) async fn json<T: DeserializeOwned>(&self, request: ApiRequest) -> Result<T> {
        let response = self.execute(request).await?;

        decode(&response.body)
    }

    /// Send and discard the body (204 No Content endpoints).
    pub(crate) async fn unit(&self, request: ApiRequest) -> Result<()> {
        self.execute(request).await.map(|_| ())
    }

    /// Send any request to the PayPal API and decode the JSON answer, for endpoints this crate
    /// does not wrap yet. `path` is relative to the base URL, such as `v1/billing/subscriptions`.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] for PayPal errors, [`Error::Transport`] when PayPal cannot be reached.
    pub async fn send_raw(&self, method: &'static str, path: &str, body: Option<&Value>) -> Result<Value> {
        let mut request = ApiRequest::new(method, path);

        if let Some(body) = body {
            request = request.json(body)?;
        }

        self.json(request).await
    }

    /// Paging query parameters (`page`, `page_size`, `total_required`).
    pub(crate) fn paged(&self, request: ApiRequest, max_page_size: Option<u32>) -> ApiRequest {
        let size = max_page_size.map_or(self.scope.page_size, |max| self.scope.page_size.clamp(1, max));

        request
            .query("page", self.scope.page)
            .query("page_size", size)
            .query("total_required", self.scope.show_totals)
    }
}

/// Decode a response body; empty bodies become `{}`.
pub(crate) fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    let body = if body.iter().all(u8::is_ascii_whitespace) {
        b"{}".as_slice()
    } else {
        body
    };

    serde_json::from_slice(body).map_err(|error| Error::Decode(error.to_string()))
}

/// A random UUID v4 for `PayPal-Request-Id`.
#[must_use]
pub fn generate_idempotency_key() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Percent-encode everything except RFC 3986 unreserved characters (`rawurlencode`).
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }

    out
}

/// Encode key/value pairs as a query string or form body.
pub(crate) fn encode_form(pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// A path segment (an id), percent-encoded.
pub(crate) fn seg(id: &str) -> String {
    encode(id)
}
