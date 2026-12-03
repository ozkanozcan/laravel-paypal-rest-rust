//! Orders v2 and its helpers (`Orders`, `Orders\Helpers`).
//!
//! <https://developer.paypal.com/docs/api/orders/v2/>

use serde::Serialize;
use serde_json::{Value, json};

use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::{Error, Result};
use crate::experience::PaymentSource;
use crate::types::Order;

fn object(body: &impl Serialize) -> Result<serde_json::Map<String, Value>> {
    match serde_json::to_value(body).map_err(|error| Error::invalid(error.to_string()))? {
        Value::Object(map) => Ok(map),
        Value::Null => Ok(serde_json::Map::new()),
        _ => Err(Error::invalid("The order body must be a JSON object.")),
    }
}

impl PayPalClient {
    /// Create an order (`createOrder()`): `POST /v2/checkout/orders`.
    ///
    /// `body` is a [`CreateOrderRequest`](crate::CreateOrderRequest) or any JSON object.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when PayPal refuses the order.
    pub async fn create_order(&self, body: &impl Serialize) -> Result<Order> {
        let request = ApiRequest::post("v2/checkout/orders").json(&object(body)?)?;

        self.json(request).await
    }

    /// Create an order with a payment source (`createOrderWithPaymentSource()`).
    ///
    /// The source, with its experience context and stored credential, is added as
    /// `payment_source`. PayPal requires `PayPal-Request-Id` for single-step orders, so one is
    /// generated when the handle has none.
    ///
    /// # Errors
    ///
    /// See [`create_order`](Self::create_order).
    pub async fn create_order_with_payment_source(
        &self,
        body: &impl Serialize,
        source: &PaymentSource,
    ) -> Result<Order> {
        let mut body = object(body)?;
        let payment_source = source.build();

        if payment_source.is_empty() {
            return self.create_order(&body).await;
        }

        body.insert("payment_source".to_owned(), Value::Object(payment_source));

        let handle = if self.has_idempotency_key() {
            self.clone()
        } else {
            self.with_idempotency_key(None)
        };

        handle.create_order(&body).await
    }

    /// Show an order (`showOrderDetails()`): `GET /v2/checkout/orders/{id}`.
    ///
    /// `fields` limits the response, such as `["payment_source"]`.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] for an unknown order.
    pub async fn show_order_details(&self, order_id: &str, fields: &[&str]) -> Result<Order> {
        let request = ApiRequest::get(format!("v2/checkout/orders/{}", seg(order_id)))
            .query_opt("fields", (!fields.is_empty()).then(|| fields.join(",")));

        self.json(request).await
    }

    /// Patch an order with a JSON Patch array (`updateOrder()`): `PATCH /v2/checkout/orders/{id}`.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when PayPal refuses the patch.
    pub async fn update_order(&self, order_id: &str, patch: &impl Serialize) -> Result<()> {
        let request = ApiRequest::patch(format!("v2/checkout/orders/{}", seg(order_id))).json(patch)?;

        self.unit(request).await
    }

    /// Confirm the payment source (`confirmOrder()`):
    /// `POST /v2/checkout/orders/{id}/confirm-payment-source`.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when PayPal refuses the source.
    pub async fn confirm_order(&self, order_id: &str, body: &impl Serialize) -> Result<Order> {
        let request = ApiRequest::post(format!("v2/checkout/orders/{}/confirm-payment-source", seg(order_id)))
            .json(&object(body)?)?;

        self.json(request).await
    }

    /// Confirm an order with a [`PaymentSource`] (`setupOrderConfirmation()`).
    ///
    /// `processing_instruction` (`ORDER_COMPLETE_ON_PAYMENT_APPROVAL`) is sent when not empty.
    ///
    /// # Errors
    ///
    /// See [`confirm_order`](Self::confirm_order).
    pub async fn setup_order_confirmation(
        &self,
        order_id: &str,
        source: &PaymentSource,
        processing_instruction: &str,
    ) -> Result<Order> {
        let mut body = json!({ "payment_source": source.build() });

        if !processing_instruction.is_empty() {
            body["processing_instruction"] = json!(processing_instruction);
        }

        self.confirm_order(order_id, &body).await
    }

    /// Authorize an approved order (`authorizePaymentOrder()`):
    /// `POST /v2/checkout/orders/{id}/authorize`.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when the order is not approved.
    pub async fn authorize_payment_order(&self, order_id: &str, body: Option<&Value>) -> Result<Order> {
        let request = ApiRequest::post(format!("v2/checkout/orders/{}/authorize", seg(order_id)));
        let request = match body {
            Some(body) => request.json(&object(body)?)?,
            None => request.empty_object(),
        };

        self.json(request).await
    }

    /// Capture an approved order (`capturePaymentOrder()`):
    /// `POST /v2/checkout/orders/{id}/capture`.
    ///
    /// Use [`with_idempotency_key`](Self::with_idempotency_key) so a retry cannot capture twice.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when the order is not approved (`ORDER_NOT_APPROVED`) or the instrument
    /// is declined (`INSTRUMENT_DECLINED`).
    pub async fn capture_payment_order(&self, order_id: &str, body: Option<&Value>) -> Result<Order> {
        let request = ApiRequest::post(format!("v2/checkout/orders/{}/capture", seg(order_id)));
        let request = match body {
            Some(body) => request.json(&object(body)?)?,
            None => request.empty_object(),
        };

        self.json(request).await
    }

    /// Add tracking to an order (`addTrackingForOrder()`): `POST /v2/checkout/orders/{id}/track`.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when PayPal refuses the tracker.
    pub async fn add_tracking_for_order(&self, order_id: &str, body: &impl Serialize) -> Result<Order> {
        let request = ApiRequest::post(format!("v2/checkout/orders/{}/track", seg(order_id))).json(body)?;

        self.json(request).await
    }

    /// Patch an order tracker (`updateTrackingForOrder()`):
    /// `PATCH /v2/checkout/orders/{id}/trackers/{tracker_id}`.
    ///
    /// # Errors
    ///
    /// [`Error::Api`] when PayPal refuses the patch.
    pub async fn update_tracking_for_order(
        &self,
        order_id: &str,
        tracker_id: &str,
        patch: &impl Serialize,
    ) -> Result<()> {
        let request = ApiRequest::patch(format!(
            "v2/checkout/orders/{}/trackers/{}",
            seg(order_id),
            seg(tracker_id)
        ))
        .json(patch)?;

        self.unit(request).await
    }

    /// Cancel an order tracker (`cancelTrackingForOrder()`).
    ///
    /// # Errors
    ///
    /// See [`update_tracking_for_order`](Self::update_tracking_for_order).
    pub async fn cancel_tracking_for_order(&self, order_id: &str, tracker_id: &str) -> Result<()> {
        let patch = json!([{ "op": "replace", "path": "/status", "value": "CANCELLED" }]);

        self.update_tracking_for_order(order_id, tracker_id, &patch).await
    }
}
