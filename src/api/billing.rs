//! Subscriptions, billing plans, catalog products and billing agreements (`Subscriptions`,
//! `BillingPlans`, `CatalogProducts`, `BillingAgreements`).
//!
//! - <https://developer.paypal.com/docs/api/subscriptions/v1/>
//! - <https://developer.paypal.com/docs/api/catalog-products/v1/>
//! - <https://developer.paypal.com/api/limited-release/reference-transactions/v1/>

use jiff::{Timestamp, ToSpan};
use serde::Serialize;
use serde_json::{Value, json};

use crate::amount::IntoDecimal;
use crate::api::zulu;
use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::Result;
use crate::types::Subscription;

impl PayPalClient {
    // ---------------------------------------------------------------------------------------
    // Subscriptions
    // ---------------------------------------------------------------------------------------

    /// Create a subscription (`createSubscription()`): `POST /v1/billing/subscriptions`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_subscription(&self, body: &impl Serialize) -> Result<Subscription> {
        self.json(ApiRequest::post("v1/billing/subscriptions").json(body)?)
            .await
    }

    /// Patch a subscription (`updateSubscription()`): `PATCH /v1/billing/subscriptions/{id}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses the patch.
    pub async fn update_subscription(&self, subscription_id: &str, patch: &impl Serialize) -> Result<()> {
        self.unit(ApiRequest::patch(format!("v1/billing/subscriptions/{}", seg(subscription_id))).json(patch)?)
            .await
    }

    /// Show a subscription (`showSubscriptionDetails()`): `GET /v1/billing/subscriptions/{id}`.
    ///
    /// `fields` asks for extra data, such as `["last_failed_payment", "plan"]`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown subscription.
    pub async fn show_subscription_details(&self, subscription_id: &str, fields: &[&str]) -> Result<Subscription> {
        let request = ApiRequest::get(format!("v1/billing/subscriptions/{}", seg(subscription_id)))
            .query_opt("fields", (!fields.is_empty()).then(|| fields.join(",")));

        self.json(request).await
    }

    async fn subscription_action(&self, subscription_id: &str, action: &str, reason: &str) -> Result<()> {
        let request = ApiRequest::post(format!("v1/billing/subscriptions/{}/{action}", seg(subscription_id)))
            .json(&json!({ "reason": reason }))?;

        self.unit(request).await
    }

    /// Activate a subscription (`activateSubscription()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn activate_subscription(&self, subscription_id: &str, reason: &str) -> Result<()> {
        self.subscription_action(subscription_id, "activate", reason).await
    }

    /// Reactivate a suspended subscription (`reactivateSubscription()`); `None` uses
    /// `Reactivating subscription`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn reactivate_subscription(&self, subscription_id: &str, reason: Option<&str>) -> Result<()> {
        self.activate_subscription(subscription_id, reason.unwrap_or("Reactivating subscription"))
            .await
    }

    /// Cancel a subscription (`cancelSubscription()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn cancel_subscription(&self, subscription_id: &str, reason: &str) -> Result<()> {
        self.subscription_action(subscription_id, "cancel", reason).await
    }

    /// Suspend a subscription (`suspendSubscription()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn suspend_subscription(&self, subscription_id: &str, reason: &str) -> Result<()> {
        self.subscription_action(subscription_id, "suspend", reason).await
    }

    /// Whether a subscription's status is `ACTIVE` (`isSubscriptionActive()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown subscription.
    pub async fn is_subscription_active(&self, subscription_id: &str) -> Result<bool> {
        Ok(self.show_subscription_details(subscription_id, &[]).await?.is_active())
    }

    /// Capture an outstanding balance (`captureSubscriptionPayment()`):
    /// `POST /v1/billing/subscriptions/{id}/capture`.
    ///
    /// Returns the transaction (200) or `{}` (202 Accepted).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn capture_subscription_payment(
        &self,
        subscription_id: &str,
        note: &str,
        amount: impl IntoDecimal,
    ) -> Result<Value> {
        let body = json!({
            "note": note,
            "capture_type": "OUTSTANDING_BALANCE",
            "amount": self.money(amount)?,
        });

        self.json(ApiRequest::post(format!("v1/billing/subscriptions/{}/capture", seg(subscription_id))).json(&body)?)
            .await
    }

    /// Change the plan or quantity (`reviseSubscription()`):
    /// `POST /v1/billing/subscriptions/{id}/revise`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn revise_subscription(&self, subscription_id: &str, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post(format!("v1/billing/subscriptions/{}/revise", seg(subscription_id))).json(body)?)
            .await
    }

    /// List a subscription's transactions (`listSubscriptionTransactions()`):
    /// `GET /v1/billing/subscriptions/{id}/transactions`.
    ///
    /// Both bounds are required by PayPal: `end` defaults to now, `start` to 30 days before `end`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses the range.
    pub async fn list_subscription_transactions(
        &self,
        subscription_id: &str,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> Result<Value> {
        let end = end.unwrap_or_else(Timestamp::now);
        let start = start.unwrap_or_else(|| end.checked_sub(720.hours()).unwrap_or(end));

        let request = ApiRequest::get(format!(
            "v1/billing/subscriptions/{}/transactions",
            seg(subscription_id)
        ))
        .query("start_time", zulu(start))
        .query("end_time", zulu(end));

        self.json(request).await
    }

    // ---------------------------------------------------------------------------------------
    // Billing plans
    // ---------------------------------------------------------------------------------------

    /// Create a plan (`createPlan()`): `POST /v1/billing/plans`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_plan(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v1/billing/plans").json(body)?).await
    }

    /// List plans (`listPlans()`): `GET /v1/billing/plans`, paged by the handle (max 20 per page).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_plans(&self) -> Result<Value> {
        self.json(self.paged(ApiRequest::get("v1/billing/plans"), Some(20)))
            .await
    }

    /// List the plans of one product (`listPlansForProduct()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_plans_for_product(&self, product_id: &str) -> Result<Value> {
        let request = self
            .paged(ApiRequest::get("v1/billing/plans"), Some(20))
            .query("product_id", product_id);

        self.json(request).await
    }

    /// Patch a plan (`updatePlan()`): `PATCH /v1/billing/plans/{id}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_plan(&self, plan_id: &str, patch: &impl Serialize) -> Result<()> {
        self.unit(ApiRequest::patch(format!("v1/billing/plans/{}", seg(plan_id))).json(patch)?)
            .await
    }

    /// Show a plan (`showPlanDetails()`): `GET /v1/billing/plans/{id}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown plan.
    pub async fn show_plan_details(&self, plan_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v1/billing/plans/{}", seg(plan_id))))
            .await
    }

    /// Activate a plan (`activatePlan()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn activate_plan(&self, plan_id: &str) -> Result<()> {
        self.unit(ApiRequest::post(format!("v1/billing/plans/{}/activate", seg(plan_id))))
            .await
    }

    /// Deactivate a plan (`deactivatePlan()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn deactivate_plan(&self, plan_id: &str) -> Result<()> {
        self.unit(ApiRequest::post(format!(
            "v1/billing/plans/{}/deactivate",
            seg(plan_id)
        )))
        .await
    }

    /// Replace pricing schemes (`updatePlanPricing()`):
    /// `POST /v1/billing/plans/{id}/update-pricing-schemes` with `{"pricing_schemes": [...]}`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_plan_pricing(&self, plan_id: &str, pricing_schemes: &[Value]) -> Result<()> {
        let request = ApiRequest::post(format!("v1/billing/plans/{}/update-pricing-schemes", seg(plan_id)))
            .json(&json!({ "pricing_schemes": pricing_schemes }))?;

        self.unit(request).await
    }

    // ---------------------------------------------------------------------------------------
    // Catalog products
    // ---------------------------------------------------------------------------------------

    /// Create a product (`createProduct()`): `POST /v1/catalogs/products`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_product(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v1/catalogs/products").json(body)?).await
    }

    /// List products (`listProducts()`), paged by the handle.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_products(&self) -> Result<Value> {
        self.json(self.paged(ApiRequest::get("v1/catalogs/products"), None))
            .await
    }

    /// Patch a product (`updateProduct()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_product(&self, product_id: &str, patch: &impl Serialize) -> Result<()> {
        self.unit(ApiRequest::patch(format!("v1/catalogs/products/{}", seg(product_id))).json(patch)?)
            .await
    }

    /// Show a product (`showProductDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown product.
    pub async fn show_product_details(&self, product_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v1/catalogs/products/{}", seg(product_id))))
            .await
    }

    // ---------------------------------------------------------------------------------------
    // Billing agreements (reference transactions, limited release)
    // ---------------------------------------------------------------------------------------

    /// Create an agreement token (`createBillingAgreementToken()`):
    /// `POST /v1/billing-agreements/agreement-tokens`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_billing_agreement_token(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v1/billing-agreements/agreement-tokens").json(body)?)
            .await
    }

    /// Show an agreement token (`getBillingAgreementTokenDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown token.
    pub async fn get_billing_agreement_token_details(&self, token_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/billing-agreements/agreement-tokens/{}",
            seg(token_id)
        )))
        .await
    }

    /// Create an agreement from an approved token (`createBillingAgreement()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_billing_agreement(&self, token_id: &str) -> Result<Value> {
        self.json(ApiRequest::post("v1/billing-agreements/agreements").json(&json!({ "token_id": token_id }))?)
            .await
    }

    /// Patch an agreement (`updateBillingAgreement()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_billing_agreement(&self, agreement_id: &str, patch: &impl Serialize) -> Result<()> {
        self.unit(ApiRequest::patch(format!("v1/billing-agreements/agreements/{}", seg(agreement_id))).json(patch)?)
            .await
    }

    /// Show an agreement (`showBillingAgreementDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown agreement.
    pub async fn show_billing_agreement_details(&self, agreement_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/billing-agreements/agreements/{}",
            seg(agreement_id)
        )))
        .await
    }

    /// Cancel an agreement (`cancelBillingAgreement()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn cancel_billing_agreement(&self, agreement_id: &str) -> Result<()> {
        self.unit(ApiRequest::post(format!(
            "v1/billing-agreements/agreements/{}/cancel",
            seg(agreement_id)
        )))
        .await
    }
}
