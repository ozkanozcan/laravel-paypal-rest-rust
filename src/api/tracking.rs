//! Shipment tracking v1 (`Trackers`).
//!
//! <https://developer.paypal.com/docs/api/tracking/v1/>

use serde::Serialize;
use serde_json::Value;

use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::Result;

impl PayPalClient {
    /// Add trackers in a batch (`addBatchTracking()`): `POST /v1/shipping/trackers-batch`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn add_batch_tracking(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v1/shipping/trackers-batch").json(body)?)
            .await
    }

    /// Add one tracker (`addTracking()`): `POST /v1/shipping/trackers`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn add_tracking(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v1/shipping/trackers").json(body)?).await
    }

    /// List trackers of a transaction (`listTrackingDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_tracking_details(&self, transaction_id: &str, tracking_number: Option<&str>) -> Result<Value> {
        let request = ApiRequest::get("v1/shipping/trackers")
            .query("transaction_id", transaction_id)
            .query_opt("tracking_number", tracking_number);

        self.json(request).await
    }

    /// Replace a tracker (`updateTrackingDetails()`); `tracking_id` is
    /// `{transaction_id}-{tracking_number}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_tracking_details(&self, tracking_id: &str, body: &impl Serialize) -> Result<()> {
        self.unit(ApiRequest::put(format!("v1/shipping/trackers/{}", seg(tracking_id))).json(body)?)
            .await
    }

    /// Show a tracker (`showTrackingDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown tracker.
    pub async fn show_tracking_details(&self, tracking_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v1/shipping/trackers/{}", seg(tracking_id))))
            .await
    }
}
