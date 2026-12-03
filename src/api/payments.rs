//! Payments v2: authorizations, captures, refunds and eligible payment methods
//! (`PaymentAuthorizations`, `PaymentCaptures`, `PaymentRefunds`, `PaymentMethodsEligibility`).
//!
//! <https://developer.paypal.com/docs/api/payments/v2/>

use serde_json::{Map, Value, json};

use crate::amount::{IntoDecimal, Money};
use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::Result;
use crate::types::{Authorization, Capture, Refund};

impl PayPalClient {
    /// The handle's currency as money.
    pub(crate) fn money(&self, amount: impl IntoDecimal) -> Result<Money> {
        Ok(Money::new(amount.into_decimal()?, self.currency()))
    }

    /// Show an authorization (`showAuthorizedPaymentDetails()`):
    /// `GET /v2/payments/authorizations/{id}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown authorization.
    pub async fn show_authorized_payment_details(&self, authorization_id: &str) -> Result<Authorization> {
        self.json(ApiRequest::get(format!(
            "v2/payments/authorizations/{}",
            seg(authorization_id)
        )))
        .await
    }

    /// Capture an authorization (`captureAuthorizedPayment()`):
    /// `POST /v2/payments/authorizations/{id}/capture`.
    ///
    /// Empty `invoice_id` and `note` are left out. The amount uses the handle's currency.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidArgument`] for an invalid amount, [`crate::Error::Api`] when
    /// PayPal refuses the capture.
    pub async fn capture_authorized_payment(
        &self,
        authorization_id: &str,
        invoice_id: &str,
        amount: impl IntoDecimal,
        note: &str,
        final_capture: bool,
    ) -> Result<Capture> {
        let mut body = Map::new();
        body.insert("amount".to_owned(), json!(self.money(amount)?));
        if !invoice_id.is_empty() {
            body.insert("invoice_id".to_owned(), json!(invoice_id));
        }
        if !note.is_empty() {
            body.insert("note_to_payer".to_owned(), json!(note));
        }
        body.insert("final_capture".to_owned(), json!(final_capture));

        let request =
            ApiRequest::post(format!("v2/payments/authorizations/{}/capture", seg(authorization_id))).json(&body)?;

        self.json(request).await
    }

    /// Reauthorize an authorization (`reAuthorizeAuthorizedPayment()`):
    /// `POST /v2/payments/authorizations/{id}/reauthorize`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn reauthorize_authorized_payment(
        &self,
        authorization_id: &str,
        amount: impl IntoDecimal,
    ) -> Result<Authorization> {
        let request = ApiRequest::post(format!(
            "v2/payments/authorizations/{}/reauthorize",
            seg(authorization_id)
        ))
        .json(&json!({ "amount": self.money(amount)? }))?;

        self.json(request).await
    }

    /// Void an authorization (`voidAuthorizedPayment()`):
    /// `POST /v2/payments/authorizations/{id}/void`.
    ///
    /// Returns `{}` for `204 No Content`, or the authorization when PayPal sends one.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn void_authorized_payment(&self, authorization_id: &str) -> Result<Value> {
        self.json(ApiRequest::post(format!(
            "v2/payments/authorizations/{}/void",
            seg(authorization_id)
        )))
        .await
    }

    /// Show a capture (`showCapturedPaymentDetails()`): `GET /v2/payments/captures/{id}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown capture.
    pub async fn show_captured_payment_details(&self, capture_id: &str) -> Result<Capture> {
        self.json(ApiRequest::get(format!("v2/payments/captures/{}", seg(capture_id))))
            .await
    }

    /// Refund part of a capture (`refundCapturedPayment()`):
    /// `POST /v2/payments/captures/{id}/refund`.
    ///
    /// Empty `invoice_id` and `note` are left out. The amount uses the handle's currency.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses the refund.
    pub async fn refund_captured_payment(
        &self,
        capture_id: &str,
        invoice_id: &str,
        amount: impl IntoDecimal,
        note: &str,
    ) -> Result<Refund> {
        let mut body = Map::new();
        body.insert("amount".to_owned(), json!(self.money(amount)?));
        if !invoice_id.is_empty() {
            body.insert("invoice_id".to_owned(), json!(invoice_id));
        }
        if !note.is_empty() {
            body.insert("note_to_payer".to_owned(), json!(note));
        }

        let request = ApiRequest::post(format!("v2/payments/captures/{}/refund", seg(capture_id))).json(&body)?;

        self.json(request).await
    }

    /// Refund a capture in full (`refundCapturedPaymentInFull()`): the body has no amount.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses the refund.
    pub async fn refund_captured_payment_in_full(
        &self,
        capture_id: &str,
        invoice_id: &str,
        note: &str,
    ) -> Result<Refund> {
        let mut body = Map::new();
        if !invoice_id.is_empty() {
            body.insert("invoice_id".to_owned(), json!(invoice_id));
        }
        if !note.is_empty() {
            body.insert("note_to_payer".to_owned(), json!(note));
        }

        let request = ApiRequest::post(format!("v2/payments/captures/{}/refund", seg(capture_id))).json(&body)?;

        self.json(request).await
    }

    /// Show a refund (`showRefundDetails()`): `GET /v2/payments/refunds/{id}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown refund.
    pub async fn show_refund_details(&self, refund_id: &str) -> Result<Refund> {
        self.json(ApiRequest::get(format!("v2/payments/refunds/{}", seg(refund_id))))
            .await
    }

    /// Find the payment methods a buyer is eligible for (`findEligiblePaymentMethods()`):
    /// `POST /v2/payments/find-eligible-methods`. `None` sends `{}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses the request.
    pub async fn find_eligible_payment_methods(&self, body: Option<&Value>) -> Result<Value> {
        let request = ApiRequest::post("v2/payments/find-eligible-methods");
        let request = match body {
            Some(body) => request.json(body)?,
            None => request.empty_object(),
        };

        self.json(request).await
    }
}
