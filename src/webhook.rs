//! Incoming webhooks: the typed [`WebhookEvent`], signature verification through PayPal's
//! `verify-webhook-signature` API, and local verification (`WebHooksVerification`,
//! `PayPalVerifyIPN::verifyIPN`, `Events\WebhookEvent`).
//!
//! <https://developer.paypal.com/docs/api/webhooks/v1/#verify-webhook-signature_post>

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::client::{ApiRequest, PayPalClient};
use crate::error::{Error, Result};
use crate::transport::Body;

/// `PAYPAL-AUTH-ALGO`.
pub const AUTH_ALGO_HEADER: &str = "paypal-auth-algo";
/// `PAYPAL-CERT-URL`.
pub const CERT_URL_HEADER: &str = "paypal-cert-url";
/// `PAYPAL-TRANSMISSION-ID`.
pub const TRANSMISSION_ID_HEADER: &str = "paypal-transmission-id";
/// `PAYPAL-TRANSMISSION-SIG`.
pub const TRANSMISSION_SIG_HEADER: &str = "paypal-transmission-sig";
/// `PAYPAL-TRANSMISSION-TIME`.
pub const TRANSMISSION_TIME_HEADER: &str = "paypal-transmission-time";

/// Hosts PayPal serves its webhook signing certificates from.
pub const CERT_HOSTS: [&str; 4] = [
    "api.paypal.com",
    "api-m.paypal.com",
    "api.sandbox.paypal.com",
    "api-m.sandbox.paypal.com",
];

/// A PayPal webhook notification, the counterpart of `Srmklive\PayPal\Events\WebhookEvent`.
///
/// The Laravel integration dispatches it as an event after verification.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WebhookEvent {
    /// The notification id (`WH-...`).
    #[serde(default)]
    pub id: String,
    /// The event type, such as `PAYMENT.CAPTURE.COMPLETED`.
    #[serde(default)]
    pub event_type: String,
    /// The resource type, such as `capture`.
    #[serde(default)]
    pub resource_type: String,
    /// A human-readable summary.
    #[serde(default)]
    pub summary: String,
    /// When the event was created (ISO 8601).
    #[serde(default)]
    pub create_time: String,
    /// The event-specific resource object.
    #[serde(default)]
    pub resource: Value,
    /// The full decoded payload.
    #[serde(skip)]
    pub raw_payload: Value,
}

impl WebhookEvent {
    /// Build from a decoded payload (`fromArray()`); missing fields are empty.
    #[must_use]
    pub fn from_value(payload: Value) -> Self {
        let text = |key: &str| {
            payload
                .get(key)
                .map(|value| match value {
                    Value::String(text) => text.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                })
                .unwrap_or_default()
        };

        Self {
            id: text("id"),
            event_type: text("event_type"),
            resource_type: text("resource_type"),
            summary: text("summary"),
            create_time: text("create_time"),
            resource: payload
                .get("resource")
                .filter(|resource| resource.is_object())
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new())),
            raw_payload: payload,
        }
    }

    /// Build from the raw request body (`fromRawBody()`); invalid JSON gives an empty event.
    #[must_use]
    pub fn from_raw_body(body: &[u8]) -> Self {
        match serde_json::from_slice::<Value>(body) {
            Ok(value @ Value::Object(_)) => Self::from_value(value),
            _ => Self::from_value(Value::Object(Map::new())),
        }
    }

    /// Whether the event type matches (`is()`).
    #[must_use]
    pub fn is(&self, event_type: &str) -> bool {
        self.event_type == event_type
    }

    /// The resource's `id` (capture id, subscription id ...).
    #[must_use]
    pub fn resource_id(&self) -> Option<&str> {
        self.resource.get("id")?.as_str()
    }

    /// Decode the resource into a type such as [`Capture`](crate::Capture) or
    /// [`Subscription`](crate::Subscription).
    ///
    /// # Errors
    ///
    /// [`Error::Decode`] when the resource does not match the type.
    pub fn resource_as<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_value(self.resource.clone()).map_err(|error| Error::Decode(error.to_string()))
    }
}

/// The signature headers PayPal sends with every webhook.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebhookHeaders {
    /// `PAYPAL-AUTH-ALGO`, such as `SHA256withRSA`.
    pub auth_algo: String,
    /// `PAYPAL-CERT-URL`.
    pub cert_url: String,
    /// `PAYPAL-TRANSMISSION-ID`.
    pub transmission_id: String,
    /// `PAYPAL-TRANSMISSION-SIG`, base64.
    pub transmission_sig: String,
    /// `PAYPAL-TRANSMISSION-TIME`.
    pub transmission_time: String,
}

impl WebhookHeaders {
    /// Read the headers through a case-insensitive lookup function.
    pub fn from_lookup<'a>(lookup: impl Fn(&str) -> Option<&'a str>) -> Self {
        let get = |name: &str| lookup(name).unwrap_or_default().trim().to_owned();

        Self {
            auth_algo: get(AUTH_ALGO_HEADER),
            cert_url: get(CERT_URL_HEADER),
            transmission_id: get(TRANSMISSION_ID_HEADER),
            transmission_sig: get(TRANSMISSION_SIG_HEADER),
            transmission_time: get(TRANSMISSION_TIME_HEADER),
        }
    }

    /// Read the headers from name/value pairs (names in any case).
    pub fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)> + Clone) -> Self {
        Self::from_lookup(|name| {
            pairs
                .clone()
                .into_iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value)
        })
    }

    /// Whether every header is present (the algorithm may be missing for local checks).
    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self.auth_algo.is_empty()
            && !self.cert_url.is_empty()
            && !self.transmission_id.is_empty()
            && !self.transmission_sig.is_empty()
            && !self.transmission_time.is_empty()
    }
}

/// Whether `url` is an `https` URL on one of PayPal's certificate hosts.
#[must_use]
pub fn is_valid_cert_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };

    parsed.scheme() == "https" && parsed.host_str().is_some_and(|host| CERT_HOSTS.contains(&host))
}

fn is_json_object(body: &[u8]) -> bool {
    matches!(serde_json::from_slice::<Value>(body), Ok(Value::Object(_)))
}

impl PayPalClient {
    /// Call `verify-webhook-signature` with a body you built (`verifyWebHook()`).
    ///
    /// Prefer [`verify_webhook`](Self::verify_webhook), which sends the event byte for byte.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when PayPal refuses the request.
    pub async fn verify_webhook_signature(&self, body: &Value) -> Result<Value> {
        self.json(ApiRequest::post("v1/notifications/verify-webhook-signature").json(body)?)
            .await
    }

    /// Verify a webhook through PayPal's API. Returns `true` when `verification_status` is
    /// `SUCCESS`.
    ///
    /// The raw body is spliced into the request unchanged: PayPal computes the signature over
    /// the exact bytes it sent, and re-encoding (key order, escaping, number format) would make
    /// valid events fail.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for missing headers, an empty webhook id or a body that is not
    /// a JSON object, [`Error::Api`] when PayPal refuses the request.
    pub async fn verify_webhook(&self, headers: &WebhookHeaders, webhook_id: &str, raw_body: &[u8]) -> Result<bool> {
        if !headers.is_complete() || webhook_id.is_empty() {
            return Err(Error::invalid("Invalid headers or webhook id provided"));
        }

        if !is_json_object(raw_body) {
            return Err(Error::invalid(
                "Invalid webhook_event: expected the raw JSON request body",
            ));
        }

        let fields = serde_json::json!({
            "auth_algo": headers.auth_algo,
            "cert_url": headers.cert_url,
            "transmission_id": headers.transmission_id,
            "transmission_sig": headers.transmission_sig,
            "transmission_time": headers.transmission_time,
            "webhook_id": webhook_id,
        })
        .to_string();

        let mut body = Vec::with_capacity(fields.len() + raw_body.len() + 20);
        body.extend_from_slice(&fields.as_bytes()[..fields.len() - 1]);
        body.extend_from_slice(b",\"webhook_event\":");
        body.extend_from_slice(raw_body);
        body.push(b'}');

        let mut request = ApiRequest::post("v1/notifications/verify-webhook-signature");
        request.body = Body::Json(body);

        let response: Value = self.json(request).await?;

        Ok(response.get("verification_status").and_then(Value::as_str) == Some("SUCCESS"))
    }

    /// Verify an incoming webhook with the configured `webhook_id` (`verifyIPN()` in the PHP
    /// package, which despite its name verifies REST webhooks).
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when no webhook id is configured, otherwise see
    /// [`verify_webhook`](Self::verify_webhook).
    pub async fn verify_webhook_request(&self, headers: &WebhookHeaders, raw_body: &[u8]) -> Result<bool> {
        let webhook_id = self
            .config()
            .webhook_id
            .clone()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| Error::Config("No webhook id configured (PAYPAL_WEBHOOK_ID).".to_owned()))?;

        self.verify_webhook(headers, &webhook_id, raw_body).await
    }

    /// Verify a webhook signature locally (`verifyWebHookLocally()`), without calling the
    /// verification API.
    ///
    /// Checks that the certificate URL is `https` on a PayPal host, downloads the certificate
    /// (cached, redirects not followed), and verifies the RSA signature over
    /// `transmission_id|transmission_time|webhook_id|crc32(body)`. Returns `false` for anything
    /// that does not verify, including unsupported algorithms (only `SHA256withRSA` is accepted).
    #[cfg(feature = "local-verify")]
    pub async fn verify_webhook_locally(&self, headers: &WebhookHeaders, webhook_id: &str, raw_body: &[u8]) -> bool {
        if !is_valid_cert_url(&headers.cert_url) {
            return false;
        }

        let Some(pem) = self.fetch_cert(&headers.cert_url).await else {
            return false;
        };

        local::verify_with_certificate(headers, webhook_id, raw_body, pem.as_bytes())
    }

    #[cfg(feature = "local-verify")]
    async fn fetch_cert(&self, url: &str) -> Option<String> {
        use std::sync::PoisonError;

        if let Some(pem) = self
            .cert_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(url)
        {
            return Some(pem.clone());
        }

        let request = crate::transport::HttpRequest {
            method: "GET".to_owned(),
            url: url.to_owned(),
            headers: Vec::new(),
            body: Body::Empty,
        };

        let response = self.transport().send(request).await.ok()?;
        let pem = String::from_utf8(response.body).ok()?;

        // Failures (and redirect bodies) are not cached, so the next request tries again.
        if response.status != 200 || !pem.contains("-----BEGIN CERTIFICATE-----") {
            return None;
        }

        self.cert_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(url.to_owned(), pem.clone());

        Some(pem)
    }
}

#[cfg(feature = "local-verify")]
mod local {
    use base64::Engine;
    use rustls_pki_types::CertificateDer;
    use rustls_pki_types::pem::PemObject;

    use super::WebhookHeaders;

    /// Verify the signature against a PEM certificate.
    pub(super) fn verify_with_certificate(
        headers: &WebhookHeaders,
        webhook_id: &str,
        raw_body: &[u8],
        pem: &[u8],
    ) -> bool {
        if headers.transmission_id.is_empty()
            || headers.transmission_time.is_empty()
            || headers.transmission_sig.is_empty()
        {
            return false;
        }

        let algorithm = if headers.auth_algo.is_empty() {
            "SHA256WITHRSA".to_owned()
        } else {
            headers.auth_algo.to_ascii_uppercase()
        };

        if algorithm != "SHA256WITHRSA" {
            return false;
        }

        let Ok(signature) = base64::engine::general_purpose::STANDARD.decode(headers.transmission_sig.as_bytes())
        else {
            return false;
        };

        let Ok(der) = CertificateDer::from_pem_slice(pem) else {
            return false;
        };

        let Ok(certificate) = webpki::EndEntityCert::try_from(&der) else {
            return false;
        };

        let message = format!(
            "{}|{}|{}|{}",
            headers.transmission_id,
            headers.transmission_time,
            webhook_id,
            crc32fast::hash(raw_body)
        );

        certificate
            .verify_signature(webpki::ring::RSA_PKCS1_2048_8192_SHA256, message.as_bytes(), &signature)
            .is_ok()
    }
}

/// Verify a webhook signature against a certificate you already have (PEM), without any HTTP.
#[cfg(feature = "local-verify")]
#[must_use]
pub fn verify_with_certificate(headers: &WebhookHeaders, webhook_id: &str, raw_body: &[u8], pem: &[u8]) -> bool {
    local::verify_with_certificate(headers, webhook_id, raw_body, pem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cert_urls_must_be_https_on_paypal_hosts() {
        assert!(is_valid_cert_url(
            "https://api.paypal.com/v1/notifications/certs/CERT-1"
        ));
        assert!(is_valid_cert_url(
            "https://api-m.sandbox.paypal.com/v1/notifications/certs/CERT-1"
        ));
        assert!(!is_valid_cert_url(
            "http://api.paypal.com/v1/notifications/certs/CERT-1"
        ));
        assert!(!is_valid_cert_url("https://evil.example/cert"));
        assert!(!is_valid_cert_url("https://api.paypal.com.evil.example/cert"));
        assert!(!is_valid_cert_url("not a url"));
    }

    #[test]
    fn events_tolerate_bad_bodies() {
        let event = WebhookEvent::from_raw_body(b"{not json");

        assert_eq!(event.id, "");
        assert!(!event.is("PAYMENT.CAPTURE.COMPLETED"));
    }
}
