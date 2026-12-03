//! Payouts and referenced payouts (`Payouts`, `ReferencedPayouts`).
//!
//! - <https://developer.paypal.com/docs/api/payments.payouts-batch/v1/>
//! - <https://developer.paypal.com/docs/api/referenced-payouts/v1/>

use serde::Serialize;
use serde_json::Value;

use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::Result;

impl PayPalClient {
    /// Create a batch payout (`createBatchPayout()`): `POST /v1/payments/payouts`.
    ///
    /// Use [`with_idempotency_key`](Self::with_idempotency_key) (or `sender_batch_id`) so a retry
    /// cannot pay twice.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_batch_payout(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v1/payments/payouts").json(body)?).await
    }

    /// Show a batch payout (`showBatchPayoutDetails()`), with optional paging of its items.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown batch.
    pub async fn show_batch_payout_details(
        &self,
        payout_batch_id: &str,
        page: Option<u32>,
        page_size: Option<u32>,
        total_required: bool,
    ) -> Result<Value> {
        let request = ApiRequest::get(format!("v1/payments/payouts/{}", seg(payout_batch_id)))
            .query_opt("page", page)
            .query_opt("page_size", page_size)
            .query_opt("total_required", total_required.then_some("true"));

        self.json(request).await
    }

    /// Show a payout item (`showPayoutItemDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown item.
    pub async fn show_payout_item_details(&self, payout_item_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/payments/payouts-item/{}",
            seg(payout_item_id)
        )))
        .await
    }

    /// Cancel an unclaimed payout item (`cancelUnclaimedPayoutItem()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when the item is not unclaimed.
    pub async fn cancel_unclaimed_payout_item(&self, payout_item_id: &str) -> Result<Value> {
        self.json(ApiRequest::post(format!(
            "v1/payments/payouts-item/{}/cancel",
            seg(payout_item_id)
        )))
        .await
    }

    /// Create a referenced batch payout (`createReferencedBatchPayout()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_referenced_batch_payout(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v1/payments/referenced-payouts").json(body)?)
            .await
    }

    /// List the items of a referenced batch (`listItemsReferencedInBatchPayout()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown batch.
    pub async fn list_items_referenced_in_batch_payout(&self, batch_payout_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/payments/referenced-payouts/{}",
            seg(batch_payout_id)
        )))
        .await
    }

    /// Create a referenced payout item (`createReferencedBatchPayoutItem()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_referenced_batch_payout_item(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v1/payments/referenced-payouts-items").json(body)?)
            .await
    }

    /// Show a referenced payout item (`showReferencedPayoutItemDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown item.
    pub async fn show_referenced_payout_item_details(&self, payout_item_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/payments/referenced-payouts-items/{}",
            seg(payout_item_id)
        )))
        .await
    }
}
