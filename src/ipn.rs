//! Classic Instant Payment Notification (IPN) verification.
//!
//! PayPal still sends IPN messages for older integrations. A listener posts the message back,
//! unchanged and prefixed with `cmd=_notify-validate`, and PayPal answers `VERIFIED` or
//! `INVALID`.
//!
//! <https://developer.paypal.com/api/nvp-soap/ipn/IPNImplementation/>

use crate::client::PayPalClient;
use crate::error::{ApiError, Error, Result};
use crate::transport::{Body, HttpRequest};

/// The answer to an IPN postback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpnStatus {
    /// The message came from PayPal.
    Verified,
    /// The message did not match what PayPal sent.
    Invalid,
}

impl IpnStatus {
    /// Whether the message is verified.
    #[must_use]
    pub fn is_verified(self) -> bool {
        self == Self::Verified
    }
}

/// Parse an IPN message (`application/x-www-form-urlencoded`) into key/value pairs, in order.
#[must_use]
pub fn parse_ipn_message(raw_body: &str) -> Vec<(String, String)> {
    raw_body
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode_component(key), decode_component(value))
        })
        .collect()
}

fn decode_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'+' => out.push(b' '),
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..=index + 2]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            byte => out.push(byte),
        }
        index += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}

impl PayPalClient {
    /// Verify a classic IPN message with PayPal's postback endpoint for the configured mode.
    ///
    /// `raw_body` must be the exact request body PayPal posted (field order and encoding
    /// unchanged).
    ///
    /// # Errors
    ///
    /// [`Error::Transport`] when PayPal cannot be reached, [`Error::Api`] for an HTTP error,
    /// [`Error::Decode`] for an answer that is neither `VERIFIED` nor `INVALID`.
    pub async fn verify_ipn(&self, raw_body: &str) -> Result<IpnStatus> {
        self.verify_ipn_at(self.config().mode.ipn_url(), raw_body).await
    }

    /// Verify an IPN message against a specific postback URL (for tests and proxies).
    ///
    /// # Errors
    ///
    /// See [`verify_ipn`](Self::verify_ipn).
    pub async fn verify_ipn_at(&self, url: &str, raw_body: &str) -> Result<IpnStatus> {
        let body = if raw_body.is_empty() {
            "cmd=_notify-validate".to_owned()
        } else {
            format!("cmd=_notify-validate&{raw_body}")
        };

        let request = HttpRequest {
            method: "POST".to_owned(),
            url: url.to_owned(),
            headers: vec![(
                "User-Agent".to_owned(),
                "laravel-paypal-rest-IPN-Verification".to_owned(),
            )],
            body: Body::Form(body),
        };

        let response = self.transport().send(request).await?;

        if response.status >= 400 {
            return Err(ApiError::from_response(response.status, &response.body, None).into());
        }

        match String::from_utf8_lossy(&response.body).trim() {
            "VERIFIED" => Ok(IpnStatus::Verified),
            "INVALID" => Ok(IpnStatus::Invalid),
            other => Err(Error::Decode(format!("Unexpected IPN answer: {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_parsed_in_order() {
        let pairs = parse_ipn_message("txn_id=61E67681CH3238416&payer_email=a%40b.com&item_name=Two+words&x=%ZZ");

        assert_eq!(pairs[0], ("txn_id".to_owned(), "61E67681CH3238416".to_owned()));
        assert_eq!(pairs[1].1, "a@b.com");
        assert_eq!(pairs[2].1, "Two words");
        assert_eq!(pairs[3].1, "%ZZ");
    }
}
