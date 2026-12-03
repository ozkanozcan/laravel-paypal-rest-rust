//! The Laravel Rust integration: config section, provider, container and the webhook handler.
#![cfg(feature = "laravel")]

mod common;

use std::sync::Arc;

use laravel::event;
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use laravel_paypal_rest::{Mode, PayPalClient, PayPalSection, PayPalServiceProvider, PayPalWebhook, WebhookEvent};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const EVENT: &str = include_str!("fixtures/event.json");
const SIGNATURE: &str = include_str!("fixtures/signature.txt");

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(PayPalServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.any("/paypal/webhook", PayPalWebhook::handler);
            });
        })
        .with_envs([
            ("PAYPAL_SANDBOX_CLIENT_ID", "client-id"),
            ("PAYPAL_SANDBOX_CLIENT_SECRET", "client-secret"),
            ("PAYPAL_MAX_RETRIES", "0"),
        ])
}

fn create() -> Application {
    configure().create()
}

fn mocked(server: &MockServer) -> Application {
    configure()
        .with_env("PAYPAL_API_URL", server.uri())
        .with_env("PAYPAL_WEBHOOK_ID", "WH-TEST")
        .create()
}

#[laravel::test(app = create)]
async fn the_client_is_a_singleton_built_from_the_config(app: Application) -> laravel::Result<()> {
    let first: Arc<PayPalClient> = app.resolve::<PayPalClient>().await.into();
    let second: Arc<PayPalClient> = app.resolve::<PayPalClient>().await.into();

    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.config().mode, Mode::Sandbox);
    assert_eq!(first.config().sandbox.client_id, "client-id");
    assert_eq!(first.base_url(), "https://api-m.sandbox.paypal.com");

    let helper = app.scope(async || laravel_paypal_rest::paypal().await).await?;
    assert_eq!(helper.currency(), "USD");

    Ok(())
}

#[laravel::test]
async fn the_section_reads_the_php_environment_variables() {
    let app = configure()
        .with_envs([
            ("PAYPAL_MODE", "live"),
            ("PAYPAL_LIVE_CLIENT_ID", "live-id"),
            ("PAYPAL_LIVE_CLIENT_SECRET", "live-secret"),
            ("PAYPAL_LIVE_APP_ID", "APP-LIVE"),
            ("PAYPAL_PAYMENT_ACTION", "Authorization"),
            ("PAYPAL_CURRENCY", "EUR"),
            ("PAYPAL_NOTIFY_URL", "https://example.com/ipn"),
            ("PAYPAL_LOCALE", "de_DE"),
            ("PAYPAL_VALIDATE_SSL", "false"),
            ("PAYPAL_TIMEOUT", "5"),
            ("PAYPAL_CONNECT_TIMEOUT", "2"),
            ("PAYPAL_MAX_RETRIES", "4"),
            ("PAYPAL_WEBHOOK_ID", "WH-1"),
            ("PAYPAL_WEBHOOK_VERIFICATION", "local"),
        ])
        .create();

    let section = app.config().section::<PayPalSection>().clone();
    let config = section.paypal_config();

    assert_eq!(config.mode, Mode::Live);
    assert_eq!(config.live.client_id, "live-id");
    assert_eq!(config.live.app_id, "APP-LIVE");
    assert_eq!(config.payment_action, "AUTHORIZE");
    assert_eq!(config.currency, "EUR");
    assert_eq!(config.notify_url.as_deref(), Some("https://example.com/ipn"));
    assert_eq!(config.locale, "de_DE");
    assert!(!config.validate_ssl);
    assert_eq!(config.timeout.as_secs(), 5);
    assert_eq!(config.connect_timeout.as_secs(), 2);
    assert_eq!(config.max_retries, 4);
    assert_eq!(config.webhook_id.as_deref(), Some("WH-1"));
    assert!(section.verifies_locally());
    assert!(!format!("{section:?}").contains("live-secret"));
}

#[laravel::test]
async fn the_section_has_the_php_defaults() {
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(PayPalServiceProvider);
        })
        .create();

    let section = app.config().section::<PayPalSection>().clone();
    let config = section.paypal_config();

    assert_eq!(config.mode, Mode::Sandbox);
    assert_eq!(config.sandbox.app_id, "APP-80W284485P519543T");
    assert_eq!(config.currency, "USD");
    assert_eq!(config.locale, "en_US");
    assert!(config.validate_ssl);
    assert_eq!(config.timeout.as_secs(), 30);
    assert_eq!(config.connect_timeout.as_secs(), 10);
    assert_eq!(config.max_retries, 2);
    assert_eq!(config.payment_action, "CAPTURE");
    assert_eq!(config.webhook_id, None);
    assert!(!section.verifies_locally());

    // Without credentials the client cannot be built.
    assert!(app.scope(async || laravel_paypal_rest::paypal().await).await.is_err());
}

fn signed(request: laravel::testing::TestRequest) -> laravel::testing::TestRequest {
    request
        .header("content-type", "application/json")
        .header("PAYPAL-AUTH-ALGO", "SHA256withRSA")
        .header(
            "PAYPAL-CERT-URL",
            "https://api.paypal.com/v1/notifications/certs/CERT-1",
        )
        .header("PAYPAL-TRANSMISSION-ID", "tx-123")
        .header("PAYPAL-TRANSMISSION-SIG", SIGNATURE.trim())
        .header("PAYPAL-TRANSMISSION-TIME", "2026-12-02T10:00:00Z")
}

async fn verification(server: &MockServer, status: &str) {
    common::mount_token(server, 1).await;
    Mock::given(method("POST"))
        .and(path("/v1/notifications/verify-webhook-signature"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "verification_status": status })))
        .expect(1)
        .mount(server)
        .await;
}

#[laravel::test]
async fn a_verified_webhook_dispatches_the_event() {
    let server = MockServer::start().await;
    verification(&server, "SUCCESS").await;
    let app = mocked(&server);

    app.scope(async || {
        let events = event::fake();

        signed(app.post("/paypal/webhook")).body(EVENT).await.assert_status(200);

        events.assert_dispatched_where::<WebhookEvent>(|event| {
            event.id == "WH-1" && event.is("PAYMENT.CAPTURE.COMPLETED") && event.resource_id() == Some("CAP-1")
        });
    })
    .await;

    let requests = server.received_requests().await.unwrap();
    let verify = requests
        .iter()
        .find(|request| request.url.path() == "/v1/notifications/verify-webhook-signature")
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&verify.body).unwrap();
    assert_eq!(body["webhook_id"], "WH-TEST");
    assert_eq!(body["webhook_event"]["id"], "WH-1");
}

#[laravel::test]
async fn a_signature_paypal_rejects_gets_401() {
    let server = MockServer::start().await;
    verification(&server, "FAILURE").await;
    let app = mocked(&server);

    app.scope(async || {
        let events = event::fake();

        signed(app.post("/paypal/webhook")).body(EVENT).await.assert_status(401);

        events.assert_not_dispatched::<WebhookEvent>();
    })
    .await;
}

#[laravel::test]
async fn bad_requests_are_refused_before_paypal_is_called() {
    let server = MockServer::start().await;
    let app = mocked(&server);

    app.scope(async || {
        let events = event::fake();

        let response = app.get("/paypal/webhook").await;
        response.assert_status(405);
        assert_eq!(response.header("allow"), Some("POST"));

        signed(app.post("/paypal/webhook"))
            .body("{not json")
            .await
            .assert_status(400);

        app.post("/paypal/webhook")
            .header("content-type", "application/json")
            .body(EVENT)
            .await
            .assert_status(400);

        events.assert_nothing_dispatched();
    })
    .await;

    assert!(server.received_requests().await.unwrap().is_empty());
}

#[laravel::test(app = create)]
async fn without_a_webhook_id_every_webhook_is_refused(app: Application) {
    signed(app.post("/paypal/webhook")).body(EVENT).await.assert_status(500);
}

#[laravel::test]
async fn a_failing_verification_call_gets_500_so_paypal_retries() {
    let server = MockServer::start().await;
    common::mount_token(&server, 1).await;
    Mock::given(method("POST"))
        .and(path("/v1/notifications/verify-webhook-signature"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let app = mocked(&server);

    signed(app.post("/paypal/webhook")).body(EVENT).await.assert_status(500);
}
