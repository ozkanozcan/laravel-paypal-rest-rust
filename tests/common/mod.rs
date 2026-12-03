#![allow(dead_code)]

use std::time::Duration;

use laravel_paypal_rest::{PayPalClient, PayPalConfig, RetryPolicy};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub const TOKEN: &str =
    "A21AAFEpH4PsADK7qSS7pSRsgzfENtu-Q1ysgEDVDESseMHBYXVJYE8ovjj68elIDy8nF26AwPhfXTIeWAZHSLIsQkSYz9ifg";

/// Mount the OAuth token endpoint, expecting `times` token requests.
pub async fn mount_token(server: &MockServer, times: u64) {
    Mock::given(method("POST"))
        .and(path("/v1/oauth2/token"))
        .and(header("authorization", "Basic Y2xpZW50LWlkOmNsaWVudC1zZWNyZXQ="))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "scope": "https://uri.paypal.com/services/invoicing",
            "access_token": TOKEN,
            "token_type": "Bearer",
            "app_id": "APP-80W284485P519543T",
            "expires_in": 31668,
            "nonce": "2020-04-03T15:35:36ZaYZlGvEkV4yVSz8g6bAKFoGSEzuy3CQcz3ljhibkOHg"
        })))
        .expect(times)
        .mount(server)
        .await;
}

/// A sandbox client pointed at the mock server, with instant retries.
pub fn client(server: &MockServer) -> PayPalClient {
    PayPalClient::builder(PayPalConfig::sandbox("client-id", "client-secret").api_url(server.uri()))
        .retry_policy(RetryPolicy::new(2).delays(Duration::ZERO, Duration::ZERO))
        .build()
        .unwrap()
}

/// A mock server with the token endpoint and a client.
pub async fn setup() -> (MockServer, PayPalClient) {
    let server = MockServer::start().await;
    mount_token(&server, 1).await;
    let paypal = client(&server);

    (server, paypal)
}

pub fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

pub fn created(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(body)
}

pub fn no_content() -> ResponseTemplate {
    ResponseTemplate::new(204)
}

/// Mount `METHOD path` answering `response`, expecting exactly one call with the bearer token.
pub async fn expect(server: &MockServer, verb: &str, route: &str, response: ResponseTemplate) {
    Mock::given(method(verb))
        .and(path(route))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(response)
        .expect(1)
        .mount(server)
        .await;
}

/// The JSON body of the last request to `route`.
pub async fn body_of(server: &MockServer, route: &str) -> Value {
    let requests = server.received_requests().await.unwrap();
    let request = requests
        .iter()
        .rev()
        .find(|request| request.url.path() == route)
        .unwrap_or_else(|| panic!("no request to {route}"));

    serde_json::from_slice(&request.body).unwrap_or(Value::Null)
}

/// The query string of the last request to `route`.
pub async fn query_of(server: &MockServer, route: &str) -> String {
    let requests = server.received_requests().await.unwrap();

    requests
        .iter()
        .rev()
        .find(|request| request.url.path() == route)
        .and_then(|request| request.url.query().map(str::to_owned))
        .unwrap_or_default()
}
