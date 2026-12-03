use ::laravel::http::{IntoResponse, Request, Response, StatusCode, header};

use crate::client::PayPalClient;
use crate::error::Error;
use crate::integration::config::PayPalSection;
use crate::webhook::{WebhookEvent, WebhookHeaders};

/// Largest accepted webhook body by default.
const DEFAULT_MAX_BODY: usize = 1024 * 1024;

/// How the handler checks signatures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verification {
    /// `POST /v1/notifications/verify-webhook-signature`.
    Api,
    /// CRC32 + RSA against PayPal's certificate.
    Local,
}

/// A ready PayPal webhook endpoint for Laravel Rust.
///
/// It verifies the signature (through PayPal's API by default, or locally with
/// `PAYPAL_WEBHOOK_VERIFICATION=local`), parses the [`WebhookEvent`] and dispatches it as a
/// Laravel Rust event, so listeners take `Event<WebhookEvent>`:
///
/// ```ignore
/// use laravel::event::{Event, listener};
/// use laravel_paypal_rest::WebhookEvent;
///
/// #[listener]
/// async fn on_paypal(event: Event<WebhookEvent>) -> laravel::Result<()> {
///     if event.is("PAYMENT.CAPTURE.COMPLETED") {
///         // mark the order paid with event.resource_id()
///     }
///     Ok(())
/// }
///
/// // src/routes/api.rs (outside the `web` group: PayPal sends no CSRF token)
/// route.post("/paypal/webhook", laravel_paypal_rest::PayPalWebhook::handler);
/// ```
///
/// Answers: `405` for another method than `POST`, `413` for a body over the limit, `400` for a
/// body that is not a JSON object or missing signature headers, `401` when the signature does
/// not verify, `500` when no webhook id is configured, the verification call fails or a listener
/// returns an error (PayPal then retries, so make listeners idempotent with `event.id`), and
/// `200` on success.
#[derive(Debug, Clone)]
pub struct PayPalWebhook {
    webhook_id: Option<String>,
    verification: Verification,
    max_body_bytes: usize,
}

impl PayPalWebhook {
    /// A handler using `PAYPAL_WEBHOOK_ID` and `PAYPAL_WEBHOOK_VERIFICATION` from the
    /// [`PayPalSection`].
    ///
    /// # Panics
    ///
    /// Panics when called outside the application's context, like `laravel::config()`.
    #[must_use]
    pub fn from_config() -> Self {
        let config = ::laravel::config();
        let section = config.get::<PayPalSection>();

        Self {
            webhook_id: section.and_then(|section| section.webhook_id.clone().filter(|id| !id.is_empty())),
            verification: if section.is_some_and(PayPalSection::verifies_locally) {
                Verification::Local
            } else {
                Verification::Api
            },
            max_body_bytes: DEFAULT_MAX_BODY,
        }
    }

    /// A handler for the given webhook id, verifying through the API.
    #[must_use]
    pub fn new(webhook_id: impl Into<String>) -> Self {
        Self {
            webhook_id: Some(webhook_id.into()).filter(|id| !id.is_empty()),
            verification: Verification::Api,
            max_body_bytes: DEFAULT_MAX_BODY,
        }
    }

    /// Verify signatures locally instead of through the API.
    #[must_use]
    pub fn verify_locally(mut self) -> Self {
        self.verification = Verification::Local;
        self
    }

    /// Set the largest accepted body in bytes (default 1 MiB). `0` keeps the default.
    #[must_use]
    pub fn max_body_bytes(mut self, bytes: usize) -> Self {
        if bytes > 0 {
            self.max_body_bytes = bytes;
        }
        self
    }

    /// A route handler: resolve the client, verify, and dispatch the [`WebhookEvent`].
    pub async fn handler(request: Request) -> Response {
        match ::laravel::resolve::<PayPalClient>().await {
            Ok(client) => Self::from_config().handle(&request, &client).await,
            Err(error) => {
                tracing::error!(error = %error, "[LaravelPayPal] PayPal client is not available");

                (StatusCode::INTERNAL_SERVER_ERROR, "paypal is not configured").into_response()
            }
        }
    }

    /// Verify the request and dispatch its [`WebhookEvent`].
    pub async fn handle(&self, request: &Request, client: &PayPalClient) -> Response {
        let event = match self.verify(request, client).await {
            Ok(event) => event,
            Err(response) => return response,
        };

        let id = event.id.clone();
        let event_type = event.event_type.clone();

        match ::laravel::event::dispatch(event).await {
            Ok(()) => StatusCode::OK.into_response(),
            Err(error) => {
                tracing::error!(id, event_type, error = %error, "[LaravelPayPal] Webhook listener failed");

                (StatusCode::INTERNAL_SERVER_ERROR, "webhook listener failed").into_response()
            }
        }
    }

    /// Verify the request and return its event, or the error response to send.
    ///
    /// # Errors
    ///
    /// The rejection response, see the type documentation for the status codes.
    pub async fn verify(&self, request: &Request, client: &PayPalClient) -> Result<WebhookEvent, Response> {
        if request.method().as_str() != "POST" {
            return Err((
                StatusCode::METHOD_NOT_ALLOWED,
                [(header::ALLOW, "POST")],
                "method not allowed",
            )
                .into_response());
        }

        let body = request.content().map_or(&[][..], |bytes| &bytes[..]);

        if body.len() > self.max_body_bytes {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "payload too large").into_response());
        }

        let Some(webhook_id) = self.webhook_id.as_deref() else {
            tracing::error!("[LaravelPayPal] PAYPAL_WEBHOOK_ID is not configured; refusing webhooks");

            return Err((StatusCode::INTERNAL_SERVER_ERROR, "webhook id is not configured").into_response());
        };

        if !matches!(
            serde_json::from_slice::<serde_json::Value>(body),
            Ok(serde_json::Value::Object(_))
        ) {
            return Err((StatusCode::BAD_REQUEST, "bad request").into_response());
        }

        let headers = WebhookHeaders::from_lookup(|name| request.header(name));

        if headers.transmission_id.is_empty()
            || headers.transmission_sig.is_empty()
            || headers.transmission_time.is_empty()
            || headers.cert_url.is_empty()
        {
            return Err((StatusCode::BAD_REQUEST, "missing signature headers").into_response());
        }

        let verified = match self.verification {
            Verification::Api => client.verify_webhook(&headers, webhook_id, body).await,
            Verification::Local => Ok(local(client, &headers, webhook_id, body).await),
        };

        match verified {
            Ok(true) => Ok(WebhookEvent::from_raw_body(body)),
            Ok(false) => Err((StatusCode::UNAUTHORIZED, "invalid signature").into_response()),
            Err(Error::InvalidArgument(_)) => Err((StatusCode::BAD_REQUEST, "bad request").into_response()),
            Err(error) => {
                tracing::error!(error = %error, "[LaravelPayPal] Webhook verification failed");

                Err((StatusCode::INTERNAL_SERVER_ERROR, "verification failed").into_response())
            }
        }
    }
}

#[cfg(feature = "local-verify")]
async fn local(client: &PayPalClient, headers: &WebhookHeaders, webhook_id: &str, body: &[u8]) -> bool {
    client.verify_webhook_locally(headers, webhook_id, body).await
}

#[cfg(not(feature = "local-verify"))]
async fn local(_client: &PayPalClient, _headers: &WebhookHeaders, _webhook_id: &str, _body: &[u8]) -> bool {
    tracing::error!("[LaravelPayPal] local webhook verification needs the `local-verify` feature");

    false
}
