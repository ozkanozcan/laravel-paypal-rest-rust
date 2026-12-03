//! Payment method tokens v3 and payment experience web profiles (`PaymentMethodsTokens`,
//! `PaymentMethodsTokens\Helpers`, `PaymentExperienceWebProfiles`).
//!
//! - <https://developer.paypal.com/docs/api/payment-tokens/v3/>
//! - <https://developer.paypal.com/docs/api/payment-experience/v1/>

use serde::Serialize;
use serde_json::Value;

use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::{Error, Result};
use crate::experience::PaymentSource;

impl PayPalClient {
    /// Create a payment token (`createPaymentSourceToken()`): `POST /v3/vault/payment-tokens`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_payment_source_token(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v3/vault/payment-tokens").json(body)?).await
    }

    /// List a customer's payment tokens (`listPaymentSourceTokens()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidArgument`] for an empty customer id, [`crate::Error::Api`] when
    /// PayPal refuses it.
    pub async fn list_payment_source_tokens(
        &self,
        customer_id: &str,
        page: u32,
        page_size: u32,
        totals: bool,
    ) -> Result<Value> {
        if customer_id.is_empty() {
            return Err(Error::invalid(
                "A customer ID must be set before listing payment tokens.",
            ));
        }

        let request = ApiRequest::get("v3/vault/payment-tokens")
            .query("customer_id", customer_id)
            .query("page", page.max(1))
            .query("page_size", page_size.max(1))
            .query("total_required", totals);

        self.json(request).await
    }

    /// Show a payment token (`showPaymentSourceTokenDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown token.
    pub async fn show_payment_source_token_details(&self, token: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v3/vault/payment-tokens/{}", seg(token))))
            .await
    }

    /// Delete a payment token (`deletePaymentSourceToken()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_payment_source_token(&self, token: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!("v3/vault/payment-tokens/{}", seg(token))))
            .await
    }

    /// Create a setup token (`createPaymentSetupToken()`): `POST /v3/vault/setup-tokens`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_payment_setup_token(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v3/vault/setup-tokens").json(body)?).await
    }

    /// Show a setup token (`showPaymentSetupTokenDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown token.
    pub async fn show_payment_setup_token_details(&self, token: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v3/vault/setup-tokens/{}", seg(token))))
            .await
    }

    /// Delete a setup token (`deletePaymentSetupToken()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_payment_setup_token(&self, token: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!("v3/vault/setup-tokens/{}", seg(token))))
            .await
    }

    /// Vault a [`PaymentSource`] (`sendPaymentMethodRequest()`): a setup token when
    /// `setup_token` is `true`, else a payment token.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn send_payment_method_request(&self, source: &PaymentSource, setup_token: bool) -> Result<Value> {
        let payload = source.token_payload();

        if setup_token {
            self.create_payment_setup_token(&payload).await
        } else {
            self.create_payment_source_token(&payload).await
        }
    }

    /// List web experience profiles (`listWebExperienceProfiles()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_web_experience_profiles(&self) -> Result<Value> {
        self.json(ApiRequest::get("v1/payment-experience/web-profiles")).await
    }

    /// Create a web experience profile (`createWebExperienceProfile()`). PayPal requires a
    /// `PayPal-Request-Id`, so one is generated when the handle has none.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_web_experience_profile(&self, body: &impl Serialize) -> Result<Value> {
        let handle = if self.has_idempotency_key() {
            self.clone()
        } else {
            self.with_idempotency_key(None)
        };

        handle
            .json(ApiRequest::post("v1/payment-experience/web-profiles").json(body)?)
            .await
    }

    /// Delete a web experience profile (`deleteWebExperienceProfile()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_web_experience_profile(&self, profile_id: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!(
            "v1/payment-experience/web-profiles/{}",
            seg(profile_id)
        )))
        .await
    }

    /// Patch a web experience profile (`patchWebExperienceProfile()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn patch_web_experience_profile(&self, profile_id: &str, patch: &impl Serialize) -> Result<()> {
        self.unit(ApiRequest::patch(format!("v1/payment-experience/web-profiles/{}", seg(profile_id))).json(patch)?)
            .await
    }

    /// Replace a web experience profile (`updateWebExperienceProfile()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_web_experience_profile(&self, profile_id: &str, body: &impl Serialize) -> Result<()> {
        self.unit(ApiRequest::put(format!("v1/payment-experience/web-profiles/{}", seg(profile_id))).json(body)?)
            .await
    }

    /// Show a web experience profile (`showWebExperienceProfileDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown profile.
    pub async fn show_web_experience_profile_details(&self, profile_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/payment-experience/web-profiles/{}",
            seg(profile_id)
        )))
        .await
    }
}
