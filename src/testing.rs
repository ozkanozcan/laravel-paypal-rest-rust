//! Test helpers: a recording transport with queued responses (`Testing\MockPayPalClient`).
//!
//! ```
//! # #[tokio::main(flavor = "current_thread")] async fn main() -> laravel_paypal_rest::Result<()> {
//! use laravel_paypal_rest::testing::MockPayPalClient;
//! use serde_json::json;
//!
//! let mock = MockPayPalClient::new();
//! mock.add_response(json!({ "id": "5O190127TN364715T", "status": "CREATED" }), 201);
//!
//! let paypal = mock.mock_provider()?;
//! let order = paypal.show_order_details("5O190127TN364715T", &[]).await?;
//!
//! assert_eq!(order.status.as_deref(), Some("CREATED"));
//! assert_eq!(mock.last_request().unwrap().path(), "/v2/checkout/orders/5O190127TN364715T");
//! # Ok(()) }
//! ```

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use crate::client::PayPalClient;
use crate::config::PayPalConfig;
use crate::error::{TransportError, TransportErrorKind};
use crate::retry::RetryPolicy;
use crate::transport::{BoxFuture, HttpRequest, HttpResponse, Transport};

#[derive(Default)]
struct State {
    queue: VecDeque<Result<HttpResponse, TransportError>>,
    history: Vec<HttpRequest>,
}

/// A [`Transport`] that answers from a queue and records every request.
///
/// Clones share the same queue and history.
#[derive(Clone, Default)]
pub struct MockTransport {
    state: Arc<Mutex<State>>,
}

impl std::fmt::Debug for MockTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockTransport")
            .field("requests", &self.request_count())
            .finish_non_exhaustive()
    }
}

impl MockTransport {
    /// An empty mock.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queue a JSON response (`addResponse()`).
    pub fn add_response(&self, body: Value, status: u16) -> &Self {
        self.push(HttpResponse::json(status, &body))
    }

    /// Queue an empty response, such as `204 No Content` (`addResponse(false, 204)`).
    pub fn add_empty_response(&self, status: u16) -> &Self {
        self.push(HttpResponse::empty(status))
    }

    /// Queue any response.
    pub fn push(&self, response: HttpResponse) -> &Self {
        self.state().queue.push_back(Ok(response));
        self
    }

    /// Queue a transport failure (no response), such as a refused connection.
    pub fn push_error(&self, kind: TransportErrorKind, message: &str) -> &Self {
        self.state().queue.push_back(Err(TransportError::new(kind, message)));
        self
    }

    /// Every request, in order (`requests()`).
    #[must_use]
    pub fn requests(&self) -> Vec<HttpRequest> {
        self.state().history.clone()
    }

    /// The last request (`lastRequest()`).
    #[must_use]
    pub fn last_request(&self) -> Option<HttpRequest> {
        self.state().history.last().cloned()
    }

    /// How many requests were sent (`requestCount()`).
    #[must_use]
    pub fn request_count(&self) -> usize {
        self.state().history.len()
    }

    /// How many queued responses are left.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.state().queue.len()
    }
}

impl Transport for MockTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        let mut state = self.state();
        state.history.push(request);
        let answer = state.queue.pop_front().unwrap_or_else(|| {
            Err(TransportError::new(
                TransportErrorKind::Other,
                "MockPayPalClient has no more queued responses.",
            ))
        });

        Box::pin(async move { answer })
    }
}

/// The PHP `MockPayPalClient`: a [`MockTransport`] plus a ready-made client.
pub type MockPayPalClient = MockTransport;

impl MockTransport {
    /// A sandbox client wired to this mock, with a fake access token so calls skip the OAuth
    /// round trip and retries turned off (`mockProvider()`).
    ///
    /// # Errors
    ///
    /// Never with the built-in configuration.
    pub fn mock_provider(&self) -> crate::Result<PayPalClient> {
        self.mock_provider_with(PayPalConfig::sandbox("mock-client-id", "mock-client-secret"))
    }

    /// Like [`mock_provider`](Self::mock_provider) with your own configuration (credentials
    /// may be empty).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Config`] when the configuration has an unsupported currency.
    pub fn mock_provider_with(&self, config: PayPalConfig) -> crate::Result<PayPalClient> {
        let client = PayPalClient::builder(config)
            .transport(self.clone())
            .retry_policy(RetryPolicy::none())
            .without_credential_check()
            .build()?;

        client.set_access_token("mock-access-token", "Bearer");

        Ok(client)
    }
}
