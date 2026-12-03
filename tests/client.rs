//! Client behaviour: token caching and refresh, retries, errors, configuration, the mock client,
//! webhook verification and IPN.

mod common;

use std::time::Duration;

use common::{TOKEN, client, expect, mount_token, ok, setup};
use laravel_paypal_rest::testing::MockPayPalClient;
use laravel_paypal_rest::{
    Amount, Decimal, Error, IpnStatus, Mode, Money, PayPalClient, PayPalConfig, RetryPolicy, TransportErrorKind,
    WebhookEvent, WebhookHeaders,
};
use serde_json::json;
use wiremock::matchers::{body_string, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// ------------------------------------------------------------------------------------------
// Access tokens
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_token_is_fetched_once_and_cached() {
    let server = MockServer::start().await;
    mount_token(&server, 1).await;
    Mock::given(method("GET"))
        .and(path("/v1/catalogs/products/P-1"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(header("accept", "application/json"))
        .and(header("accept-language", "en_US"))
        .respond_with(ok(json!({ "id": "P-1" })))
        .expect(3)
        .mount(&server)
        .await;

    let paypal = client(&server);
    let clone = paypal.clone();

    paypal.show_product_details("P-1").await.unwrap();
    clone.show_product_details("P-1").await.unwrap();
    paypal.with_page(3).show_product_details("P-1").await.unwrap();

    let token = paypal.cached_access_token().unwrap();
    assert_eq!(token.app_id.as_deref(), Some("APP-80W284485P519543T"));
    assert_eq!(paypal.app_id(), "APP-80W284485P519543T");
    assert!(!format!("{token:?}").contains(TOKEN));

    let requests = server.received_requests().await.unwrap();
    let oauth = &requests[0];
    assert_eq!(String::from_utf8_lossy(&oauth.body), "grant_type=client_credentials");
    assert_eq!(
        oauth.headers.get("content-type").unwrap(),
        "application/x-www-form-urlencoded"
    );
}

#[tokio::test]
async fn concurrent_calls_share_one_token_request() {
    let server = MockServer::start().await;
    mount_token(&server, 1).await;
    Mock::given(method("GET"))
        .and(path("/v1/notifications/webhooks"))
        .respond_with(ok(json!({ "webhooks": [] })))
        .expect(5)
        .mount(&server)
        .await;

    let paypal = client(&server);
    let calls = (0..5).map(|_| {
        let paypal = paypal.clone();
        tokio::spawn(async move { paypal.list_webhooks().await })
    });

    for call in calls {
        call.await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn an_expired_token_is_refreshed() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/oauth2/token"))
        .respond_with(ok(
            json!({ "access_token": "short", "token_type": "Bearer", "expires_in": 30 }),
        ))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/notifications/webhooks"))
        .respond_with(ok(json!({})))
        .expect(2)
        .mount(&server)
        .await;

    // 30 seconds is inside the 60 second safety margin, so every call needs a new token.
    let paypal = client(&server);
    paypal.list_webhooks().await.unwrap();
    paypal.list_webhooks().await.unwrap();
}

#[tokio::test]
async fn a_401_refreshes_the_token_once_and_resends() {
    let server = MockServer::start().await;
    mount_token(&server, 2).await;
    Mock::given(method("GET"))
        .and(path("/v1/notifications/webhooks"))
        .respond_with(ResponseTemplate::new(401).set_body_json(
            json!({ "error": "invalid_token", "error_description": "Token signature verification failed" }),
        ))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/notifications/webhooks"))
        .respond_with(ok(json!({ "webhooks": [] })))
        .expect(1)
        .mount(&server)
        .await;

    client(&server).list_webhooks().await.unwrap();
}

#[tokio::test]
async fn a_token_set_by_hand_is_used_and_never_refreshed() {
    let server = MockServer::start().await;
    mount_token(&server, 0).await;
    Mock::given(method("GET"))
        .and(path("/v1/notifications/webhooks"))
        .and(header("authorization", "Bearer manual"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({ "error": "invalid_token", "error_description": "expired" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let paypal = client(&server);
    paypal.set_access_token("manual", "Bearer");

    let error = paypal.list_webhooks().await.unwrap_err();
    assert_eq!(error.http_status(), 401);
    assert_eq!(error.api().unwrap().name(), "invalid_token");
    assert_eq!(error.api().unwrap().message(), "expired");
}

#[tokio::test]
async fn invalid_credentials_surface_the_oauth_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/oauth2/token"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(
                json!({ "error": "invalid_client", "error_description": "Client Authentication failed" }),
            ),
        )
        .expect(1)
        .mount(&server)
        .await;

    let error = client(&server).get_access_token().await.unwrap_err();
    let api = error.api().unwrap();

    assert!(api.is_unauthorized());
    assert_eq!(api.name(), "invalid_client");
    assert!(!error.to_string().contains("client-secret"));
}

// ------------------------------------------------------------------------------------------
// Retries
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn get_requests_are_retried_on_5xx() {
    let (server, paypal) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v1/catalogs/products/P-1"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    expect(&server, "GET", "/v1/catalogs/products/P-1", ok(json!({ "id": "P-1" }))).await;

    assert_eq!(paypal.show_product_details("P-1").await.unwrap()["id"], "P-1");
}

#[tokio::test]
async fn retries_stop_after_max_retries() {
    let (server, paypal) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v1/catalogs/products/P-1"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({ "name": "INTERNAL_SERVER_ERROR", "message": "An internal server error occurred.", "debug_id": "90957fca61718" })))
        .expect(3)
        .mount(&server)
        .await;

    let error = paypal.show_product_details("P-1").await.unwrap_err();
    assert_eq!(error.http_status(), 500);
    assert_eq!(error.api().unwrap().debug_id(), Some("90957fca61718"));
}

#[tokio::test]
async fn the_token_request_is_retried_although_it_is_a_post() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/oauth2/token"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    mount_token(&server, 1).await;

    let token = client(&server).get_access_token().await.unwrap();
    assert_eq!(token.access_token, TOKEN);
}

#[tokio::test]
async fn post_requests_are_not_retried_without_an_idempotency_key() {
    let (server, paypal) = setup().await;
    Mock::given(method("POST"))
        .and(path("/v2/checkout/orders/O-1/capture"))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;

    assert_eq!(
        paypal
            .capture_payment_order("O-1", None)
            .await
            .unwrap_err()
            .http_status(),
        502
    );
}

#[tokio::test]
async fn post_requests_with_an_idempotency_key_are_retried() {
    let (server, paypal) = setup().await;
    Mock::given(method("POST"))
        .and(path("/v2/checkout/orders/O-1/capture"))
        .and(header("paypal-request-id", "key-1"))
        .respond_with(ResponseTemplate::new(502))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v2/checkout/orders/O-1/capture"))
        .and(header("paypal-request-id", "key-1"))
        .respond_with(ok(json!({ "id": "O-1", "status": "COMPLETED" })))
        .expect(1)
        .mount(&server)
        .await;

    let order = paypal
        .with_idempotency_key(Some("key-1"))
        .capture_payment_order("O-1", None)
        .await
        .unwrap();
    assert!(order.is_completed());
}

#[tokio::test]
async fn rate_limits_honour_retry_after() {
    let (server, paypal) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v1/catalogs/products/P-1"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/catalogs/products/P-2"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "120")
                .set_body_json(json!({ "name": "RATE_LIMIT_REACHED", "message": "Too many requests." })),
        )
        .expect(1)
        .mount(&server)
        .await;
    expect(&server, "GET", "/v1/catalogs/products/P-1", ok(json!({ "id": "P-1" }))).await;

    paypal.show_product_details("P-1").await.unwrap();

    // A Retry-After over the 10 second cap is returned to the caller instead of blocking.
    let error = paypal.show_product_details("P-2").await.unwrap_err();
    assert!(error.api().unwrap().is_rate_limit());
}

#[tokio::test]
async fn connection_errors_are_retried_even_for_post() {
    let mock = MockPayPalClient::new();
    mock.push_error(TransportErrorKind::Connect, "connection refused");
    mock.add_response(json!({ "id": "PROD-1" }), 201);

    let paypal = PayPalClient::builder(PayPalConfig::sandbox("id", "secret"))
        .transport(mock.clone())
        .retry_policy(RetryPolicy::new(1).delays(Duration::ZERO, Duration::ZERO))
        .build()
        .unwrap();
    paypal.set_access_token("mock", "Bearer");

    paypal.create_product(&json!({ "name": "x" })).await.unwrap();
    assert_eq!(mock.request_count(), 2);

    // A timeout on a POST may have reached PayPal, so it is not resent.
    mock.push_error(TransportErrorKind::Timeout, "timed out");
    let error = paypal.create_product(&json!({ "name": "x" })).await.unwrap_err();
    assert!(matches!(error, Error::Transport(_)));
    assert_eq!(mock.request_count(), 3);
}

#[test]
fn the_retry_policy_matches_the_php_package() {
    let policy = RetryPolicy::default();

    assert!(RetryPolicy::is_safe_to_retry("GET", false, "/v1/x"));
    assert!(RetryPolicy::is_safe_to_retry("put", false, "/v1/x"));
    assert!(!RetryPolicy::is_safe_to_retry("POST", false, "/v2/checkout/orders"));
    assert!(RetryPolicy::is_safe_to_retry("POST", true, "/v2/checkout/orders"));
    assert!(RetryPolicy::is_safe_to_retry("POST", false, "/v1/oauth2/token"));

    assert_eq!(policy.backoff(1), Duration::from_millis(500));
    assert_eq!(policy.backoff(3), Duration::from_secs(2));
    assert_eq!(policy.backoff(10), Duration::from_secs(8));

    assert_eq!(policy.after_status(0, true, 404, None), None);
    assert_eq!(
        policy.after_status(0, true, 500, None),
        Some(Duration::from_millis(500))
    );
    assert_eq!(policy.after_status(2, true, 500, None), None);
    assert_eq!(policy.after_status(0, false, 500, None), None);
    assert_eq!(
        policy.after_status(0, true, 429, Some("3")),
        Some(Duration::from_secs(3))
    );
    assert_eq!(policy.after_status(0, true, 429, Some("11")), None);
    assert_eq!(
        policy.after_status(0, true, 429, Some("Wed, 21 Oct 2015 07:28:00 GMT")),
        Some(Duration::ZERO)
    );
    assert_eq!(
        policy.after_error(0, false, TransportErrorKind::Connect),
        Some(Duration::from_millis(500))
    );
    assert_eq!(policy.after_error(0, false, TransportErrorKind::Timeout), None);
    assert_eq!(policy.after_error(0, true, TransportErrorKind::Other), None);
}

// ------------------------------------------------------------------------------------------
// Errors
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn api_errors_carry_name_debug_id_details_and_links() {
    let (server, paypal) = setup().await;
    Mock::given(method("POST"))
        .and(path("/v2/checkout/orders/O-1/capture"))
        .respond_with(ResponseTemplate::new(422).insert_header("paypal-debug-id", "hdr-debug").set_body_json(json!({
            "name": "UNPROCESSABLE_ENTITY",
            "details": [{ "issue": "INSTRUMENT_DECLINED", "description": "The instrument presented was either declined by the processor or bank, or it can't be used for this payment." }],
            "message": "The requested action could not be performed, semantically incorrect, or failed business validation.",
            "debug_id": "f8cdc6f3b6ec0",
            "links": [{ "href": "https://developer.paypal.com/docs/api/orders/v2/#error-INSTRUMENT_DECLINED", "rel": "information_link", "method": "GET" }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/checkout/orders/missing"))
        .respond_with(
            ResponseTemplate::new(404)
                .insert_header("paypal-debug-id", "hdr-debug")
                .set_body_string("Not Found"),
        )
        .mount(&server)
        .await;

    let error = paypal.capture_payment_order("O-1", None).await.unwrap_err();
    let api = error.api().unwrap();
    assert!(api.is_unprocessable());
    assert_eq!(api.name(), "UNPROCESSABLE_ENTITY");
    assert_eq!(api.debug_id(), Some("f8cdc6f3b6ec0"));
    assert_eq!(api.issue(), Some("INSTRUMENT_DECLINED"));
    assert_eq!(api.details().len(), 1);
    assert_eq!(
        api.information_link(),
        Some("https://developer.paypal.com/docs/api/orders/v2/#error-INSTRUMENT_DECLINED")
    );
    assert!(error.to_string().contains("UNPROCESSABLE_ENTITY"));
    assert!(error.to_string().contains("f8cdc6f3b6ec0"));

    let error = paypal.show_order_details("missing", &[]).await.unwrap_err();
    let api = error.api().unwrap();
    assert!(api.is_not_found());
    assert_eq!(api.name(), "HTTP_404");
    assert_eq!(api.message(), "Not Found");
    assert_eq!(api.debug_id(), Some("hdr-debug"));
    assert_eq!(api.raw(), &json!("Not Found"));
}

#[tokio::test]
async fn malformed_success_bodies_are_decode_errors() {
    let (server, paypal) = setup().await;
    expect(
        &server,
        "GET",
        "/v2/checkout/orders/O-1",
        ResponseTemplate::new(200).set_body_string("<html>"),
    )
    .await;

    assert!(matches!(
        paypal.show_order_details("O-1", &[]).await.unwrap_err(),
        Error::Decode(_)
    ));
}

#[tokio::test]
async fn unreachable_servers_are_transport_errors_without_secrets() {
    let config = PayPalConfig::sandbox("client-id", "super-secret")
        .api_url("http://127.0.0.1:9")
        .max_retries(0)
        .timeouts(Duration::from_secs(2), Duration::from_secs(1));
    let error = PayPalClient::new(config).unwrap().list_webhooks().await.unwrap_err();

    assert!(matches!(error, Error::Transport(_)));
    assert_eq!(error.http_status(), 0);
    assert!(!error.to_string().contains("super-secret"));
}

// ------------------------------------------------------------------------------------------
// Configuration and handles
// ------------------------------------------------------------------------------------------

#[test]
fn configuration_is_validated_like_the_php_constructor() {
    let error = PayPalClient::new(PayPalConfig::sandbox("", "secret")).unwrap_err();
    assert!(error.to_string().contains("client_id missing"));

    let error = PayPalClient::new(PayPalConfig::live("id", "")).unwrap_err();
    assert!(error.to_string().contains("client_secret missing"));

    let error = PayPalClient::new(PayPalConfig::sandbox("id", "secret").currency("RUB")).unwrap_err();
    assert!(error.to_string().contains("not a supported PayPal currency"));

    assert_eq!(Mode::parse("sandbox"), Mode::Sandbox);
    assert_eq!(Mode::parse("anything"), Mode::Live);
    assert_eq!(
        PayPalConfig::live("id", "secret").base_url(),
        "https://api-m.paypal.com"
    );
    assert_eq!(
        PayPalConfig::sandbox("id", "secret").base_url(),
        "https://api-m.sandbox.paypal.com"
    );
    assert_eq!(
        PayPalConfig::default().payment_action("Authorization").payment_action,
        "AUTHORIZE"
    );
    assert_eq!(PayPalConfig::default().payment_action("Sale").payment_action, "CAPTURE");

    let config = PayPalConfig::sandbox("id", "very-secret");
    assert!(!format!("{config:?}").contains("very-secret"));
    let paypal = PayPalClient::new(config).unwrap();
    assert!(!format!("{paypal:?}").contains("very-secret"));
}

#[test]
fn handles_carry_their_own_settings() {
    let paypal = PayPalClient::new(PayPalConfig::sandbox("id", "secret")).unwrap();

    let eur = paypal.with_currency("eur").unwrap();
    assert_eq!(eur.currency(), "EUR");
    assert_eq!(paypal.currency(), "USD");
    assert!(paypal.with_currency("XYZ").is_err());

    let tagged = paypal
        .with_partner_attribution_id("ACME_SP")
        .with_headers([("X-Custom", "1"), ("x-custom", "2")]);
    assert_eq!(tagged.request_header("PayPal-Partner-Attribution-Id"), Some("ACME_SP"));
    assert_eq!(tagged.request_header("X-CUSTOM"), Some("2"));
    assert!(paypal.request_header("PayPal-Partner-Attribution-Id").is_none());

    let keyed = paypal.with_idempotency_key(None);
    assert_eq!(keyed.request_header("PayPal-Request-Id").unwrap().len(), 36);
    assert!(!paypal.has_idempotency_key());

    assert_eq!(paypal.with_page(0).page(), 1);
    assert_eq!(paypal.with_page_size(7).page_size(), 7);
}

#[test]
fn amounts_are_decimal_strings() {
    assert_eq!(Amount::format(Decimal::new(1005, 1), "USD"), "100.50");
    assert_eq!(Amount::format(Decimal::new(12345, 3), "EUR"), "12.35");
    assert_eq!(Amount::format(Decimal::new(-12345, 3), "EUR"), "-12.35");
    assert_eq!(Amount::format(Decimal::new(1005, 1), "huf"), "101");
    assert_eq!(Amount::decimals("TWD"), 0);
    assert_eq!(Amount::parse("0.1", "USD").unwrap(), "0.10");
    assert!(Amount::parse("1,5", "USD").is_err());
    assert_eq!(Amount::percentage(Decimal::new(8875, 3)), "8.875");
    assert_eq!(Amount::percentage(Decimal::new(19, 0)), "19.00");
    assert_eq!(Amount::percentage(Decimal::new(12_345_678, 7)), "1.234568");

    let money = Money::from_minor(1999, "usd");
    assert_eq!(
        serde_json::to_value(&money).unwrap(),
        json!({ "currency_code": "USD", "value": "19.99" })
    );
    assert_eq!(Money::from_minor(500, "JPY").value, "500");
    assert_eq!(money.to_string(), "19.99 USD");
}

// ------------------------------------------------------------------------------------------
// The mock client
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_mock_client_queues_responses_and_records_requests() {
    let mock = MockPayPalClient::new();
    mock.add_response(json!({ "id": "O-1", "status": "CREATED" }), 201)
        .add_empty_response(204);

    let paypal = mock.mock_provider().unwrap();
    let order = paypal.show_order_details("O-1", &[]).await.unwrap();
    assert_eq!(order.status.as_deref(), Some("CREATED"));
    paypal.update_order("O-1", &json!([])).await.unwrap();

    assert_eq!(mock.request_count(), 2);
    let last = mock.last_request().unwrap();
    assert_eq!(last.method, "PATCH");
    assert_eq!(last.path(), "/v2/checkout/orders/O-1");
    assert_eq!(last.header("authorization"), Some("Bearer mock-access-token"));
    assert_eq!(last.body.json(), Some(json!([])));
    assert!(!format!("{last:?}").contains("mock-access-token"));

    let error = paypal.list_webhooks().await.unwrap_err();
    assert!(error.to_string().contains("no more queued responses"));
}

// ------------------------------------------------------------------------------------------
// Webhooks
// ------------------------------------------------------------------------------------------

const EVENT: &str = include_str!("fixtures/event.json");
#[cfg(feature = "local-verify")]
const CERT: &str = include_str!("fixtures/cert.pem");
const SIGNATURE: &str = include_str!("fixtures/signature.txt");
const CERT_URL: &str = "https://api.paypal.com/v1/notifications/certs/CERT-360caa42-fca2a594-1d93a270";

fn signed_headers() -> WebhookHeaders {
    WebhookHeaders::from_pairs([
        ("PAYPAL-AUTH-ALGO", "SHA256withRSA"),
        ("PAYPAL-CERT-URL", CERT_URL),
        ("PAYPAL-TRANSMISSION-ID", "tx-123"),
        ("PAYPAL-TRANSMISSION-SIG", SIGNATURE.trim()),
        ("PAYPAL-TRANSMISSION-TIME", "2026-12-02T10:00:00Z"),
    ])
}

#[test]
fn webhook_events_parse_like_the_php_value_object() {
    let event = WebhookEvent::from_raw_body(EVENT.as_bytes());

    assert_eq!(event.id, "WH-1");
    assert!(event.is("PAYMENT.CAPTURE.COMPLETED"));
    assert_eq!(event.resource_type, "capture");
    assert_eq!(event.summary, "Payment completed");
    assert_eq!(event.create_time, "2026-12-02T10:00:00Z");
    assert_eq!(event.resource_id(), Some("CAP-1"));
    assert_eq!(event.raw_payload["resource"]["status"], "COMPLETED");

    let capture: laravel_paypal_rest::Capture = event.resource_as().unwrap();
    assert_eq!(capture.status.as_deref(), Some("COMPLETED"));
}

#[tokio::test]
async fn webhooks_are_verified_through_the_api_with_the_raw_body() {
    let (server, paypal) = setup().await;
    // Key order and spacing must survive: the body is spliced in byte for byte.
    let raw = r#"{"z":1,  "id":"WH-1","amount":1.10}"#;
    let expected = format!(
        r#"{{"auth_algo":"SHA256withRSA","cert_url":"{CERT_URL}","transmission_id":"tx-123","transmission_sig":"{}","transmission_time":"2026-12-02T10:00:00Z","webhook_id":"WH-TEST","webhook_event":{raw}}}"#,
        SIGNATURE.trim()
    );
    Mock::given(method("POST"))
        .and(path("/v1/notifications/verify-webhook-signature"))
        .and(body_string(expected))
        .respond_with(ok(json!({ "verification_status": "SUCCESS" })))
        .expect(1)
        .mount(&server)
        .await;

    assert!(
        paypal
            .verify_webhook(&signed_headers(), "WH-TEST", raw.as_bytes())
            .await
            .unwrap()
    );

    assert!(
        paypal
            .verify_webhook(&WebhookHeaders::default(), "WH-TEST", raw.as_bytes())
            .await
            .is_err()
    );
    assert!(
        paypal
            .verify_webhook(&signed_headers(), "WH-TEST", b"[1]")
            .await
            .is_err()
    );
    assert!(
        paypal
            .verify_webhook_request(&signed_headers(), raw.as_bytes())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_failed_api_verification_is_false() {
    let (server, paypal) = setup().await;
    expect(
        &server,
        "POST",
        "/v1/notifications/verify-webhook-signature",
        ok(json!({ "verification_status": "FAILURE" })),
    )
    .await;

    assert!(
        !paypal
            .verify_webhook(&signed_headers(), "WH-TEST", EVENT.as_bytes())
            .await
            .unwrap()
    );

    expect(
        &server,
        "POST",
        "/v1/custom",
        ok(json!({ "verification_status": "SUCCESS" })),
    )
    .await;
    assert_eq!(
        paypal.send_raw("POST", "v1/custom", Some(&json!({}))).await.unwrap()["verification_status"],
        "SUCCESS"
    );
}

#[cfg(feature = "local-verify")]
#[tokio::test]
async fn webhooks_are_verified_locally_against_the_certificate() {
    use laravel_paypal_rest::transport::HttpResponse;

    let mock = MockPayPalClient::new();
    mock.push(HttpResponse {
        status: 200,
        headers: Vec::new(),
        body: CERT.as_bytes().to_vec(),
    });
    let paypal = mock.mock_provider().unwrap();

    assert!(
        paypal
            .verify_webhook_locally(&signed_headers(), "WH-TEST", EVENT.as_bytes())
            .await
    );
    // The certificate is cached: no second download.
    assert!(
        paypal
            .verify_webhook_locally(&signed_headers(), "WH-TEST", EVENT.as_bytes())
            .await
    );
    assert_eq!(mock.request_count(), 1);
    assert_eq!(mock.last_request().unwrap().url, CERT_URL);

    // A tampered body, another webhook id or an untrusted certificate URL fail.
    assert!(
        !paypal
            .verify_webhook_locally(&signed_headers(), "WH-TEST", b"{\"id\":\"WH-2\"}")
            .await
    );
    assert!(
        !paypal
            .verify_webhook_locally(&signed_headers(), "WH-OTHER", EVENT.as_bytes())
            .await
    );

    let mut evil = signed_headers();
    evil.cert_url = "https://evil.example/cert.pem".to_owned();
    assert!(!paypal.verify_webhook_locally(&evil, "WH-TEST", EVENT.as_bytes()).await);

    let mut sha1 = signed_headers();
    sha1.auth_algo = "SHA1withRSA".to_owned();
    assert!(!laravel_paypal_rest::webhook::verify_with_certificate(
        &sha1,
        "WH-TEST",
        EVENT.as_bytes(),
        CERT.as_bytes()
    ));
    assert!(laravel_paypal_rest::webhook::verify_with_certificate(
        &signed_headers(),
        "WH-TEST",
        EVENT.as_bytes(),
        CERT.as_bytes()
    ));
}

// ------------------------------------------------------------------------------------------
// Classic IPN
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn ipn_messages_are_posted_back_unchanged() {
    let server = MockServer::start().await;
    let message =
        "mc_gross=19.95&protection_eligibility=Eligible&txn_id=61E67681CH3238416&payer_email=buyer%40example.com";
    Mock::given(method("POST"))
        .and(path("/cgi-bin/webscr"))
        .and(body_string(format!("cmd=_notify-validate&{message}")))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .respond_with(ResponseTemplate::new(200).set_body_string("VERIFIED"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/cgi-bin/webscr"))
        .respond_with(ResponseTemplate::new(200).set_body_string("INVALID"))
        .mount(&server)
        .await;

    let paypal = PayPalClient::new(PayPalConfig::sandbox("id", "secret")).unwrap();
    let url = format!("{}/cgi-bin/webscr", server.uri());

    assert_eq!(paypal.verify_ipn_at(&url, message).await.unwrap(), IpnStatus::Verified);
    assert!(!paypal.verify_ipn_at(&url, "txn_id=forged").await.unwrap().is_verified());
    assert_eq!(
        Mode::Sandbox.ipn_url(),
        "https://ipnpb.sandbox.paypal.com/cgi-bin/webscr"
    );
    assert_eq!(Mode::Live.ipn_url(), "https://ipnpb.paypal.com/cgi-bin/webscr");
}
