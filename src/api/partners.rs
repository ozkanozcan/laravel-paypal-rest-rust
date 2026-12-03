//! Partner referrals and identity (`PartnerReferrals`, `Identity`).
//!
//! - <https://developer.paypal.com/docs/api/partner-referrals/v2/>
//! - <https://developer.paypal.com/docs/api/identity/v1/>
//! - <https://developer.paypal.com/docs/api/identity/v2/>

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::Result;

const SCIM_JSON: &str = "application/scim+json";

/// The fields of `createMerchantApplication()`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MerchantApplication {
    /// The application name.
    pub client_name: String,
    /// Redirect URIs.
    pub redirect_uris: Vec<String>,
    /// Contact email addresses.
    pub contacts: Vec<String>,
    /// The merchant's payer id.
    pub payer_id: String,
    /// The migrated app id.
    pub migrated_app: String,
    /// `web` (default) or `native`.
    pub application_type: String,
    /// Logo URL; left out when empty.
    pub logo_uri: String,
}

impl PayPalClient {
    /// Create a partner referral (`createPartnerReferral()`): `POST /v2/customer/partner-referrals`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_partner_referral(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v2/customer/partner-referrals").json(body)?)
            .await
    }

    /// Show referral data (`showReferralData()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown referral.
    pub async fn show_referral_data(&self, partner_referral_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v2/customer/partner-referrals/{}",
            seg(partner_referral_id)
        )))
        .await
    }

    /// Find a seller by tracking id (`listSellerTrackingInformation()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_seller_tracking_information(&self, partner_id: &str, tracking_id: &str) -> Result<Value> {
        let request = ApiRequest::get(format!(
            "v1/customer/partners/{}/merchant-integrations",
            seg(partner_id)
        ))
        .query("tracking_id", tracking_id);

        self.json(request).await
    }

    /// Show a seller's onboarding status (`showSellerStatus()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn show_seller_status(&self, partner_id: &str, merchant_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/customer/partners/{}/merchant-integrations/{}",
            seg(partner_id),
            seg(merchant_id)
        )))
        .await
    }

    /// List merchant credentials (`listMerchantCredentials()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_merchant_credentials(&self, partner_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/customer/partners/{}/merchant-integrations/credentials",
            seg(partner_id)
        )))
        .await
    }

    /// The account's OpenID Connect profile (`showProfileInfo()`):
    /// `GET /v1/identity/openidconnect/userinfo?schema=openid`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn show_profile_info(&self) -> Result<Value> {
        let request = ApiRequest::get("v1/identity/openidconnect/userinfo")
            .query("schema", "openid")
            .header("Content-Type", "application/x-www-form-urlencoded");

        self.json(request).await
    }

    /// List SCIM users (`listUsers()`); `filter` is a SCIM filter such as `userName eq "x"`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_users(
        &self,
        filter: Option<&str>,
        start_index: Option<u32>,
        count: Option<u32>,
    ) -> Result<Value> {
        let request = ApiRequest::get("v2/scim/Users")
            .query_opt("filter", filter.filter(|filter| !filter.is_empty()))
            .query_opt("startIndex", start_index)
            .query_opt("count", count)
            .header("Content-Type", SCIM_JSON);

        self.json(request).await
    }

    /// Show a SCIM user (`showUserDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown user.
    pub async fn show_user_details(&self, user_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v2/scim/Users/{}", seg(user_id))).header("Content-Type", SCIM_JSON))
            .await
    }

    /// Delete a SCIM user (`deleteUser()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_user(&self, user_id: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!("v2/scim/Users/{}", seg(user_id))).header("Content-Type", SCIM_JSON))
            .await
    }

    /// Register a merchant application (`createMerchantApplication()`):
    /// `POST /v1/identity/applications`. Empty fields are left out.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_merchant_application(&self, application: &MerchantApplication) -> Result<Value> {
        let mut body = Map::new();
        let application_type = if application.application_type.is_empty() {
            "web"
        } else {
            &application.application_type
        };

        body.insert("application_type".to_owned(), json!(application_type));
        if !application.redirect_uris.is_empty() {
            body.insert("redirect_uris".to_owned(), json!(application.redirect_uris));
        }
        for (key, value) in [
            ("client_name", &application.client_name),
            ("payer_id", &application.payer_id),
            ("migrated_app", &application.migrated_app),
            ("logo_uri", &application.logo_uri),
        ] {
            if !value.is_empty() {
                body.insert(key.to_owned(), json!(value));
            }
        }
        if !application.contacts.is_empty() {
            body.insert("contacts".to_owned(), json!(application.contacts));
        }

        self.json(ApiRequest::post("v1/identity/applications").json(&body)?)
            .await
    }

    /// Enable account features (`setAccountProperties()`); property defaults to
    /// `BRAINTREE_MERCHANT`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn set_account_properties(&self, features: &[Value], account_property: Option<&str>) -> Result<Value> {
        let body = json!({
            "account_property": account_property.unwrap_or("BRAINTREE_MERCHANT"),
            "features": features,
        });

        self.json(ApiRequest::post("v1/identity/account-settings").json(&body)?)
            .await
    }

    /// Disable account features (`disableAccountProperties()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn disable_account_properties(&self, account_property: Option<&str>) -> Result<Value> {
        let body = json!({ "account_property": account_property.unwrap_or("BRAINTREE_MERCHANT") });

        self.json(ApiRequest::post("v1/identity/account-settings/deactivate").json(&body)?)
            .await
    }

    /// Generate a client token for the JS SDK (`getClientToken()` / `generateClientToken()`):
    /// `POST /v1/identity/generate-token`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn get_client_token(&self) -> Result<Value> {
        self.json(ApiRequest::post("v1/identity/generate-token")).await
    }

    /// Generate a Fastlane client token for the given domains (`generateFastlaneClientToken()`):
    /// `POST /v1/oauth2/token` with `response_type=client_token`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn generate_fastlane_client_token(&self, domains: &[&str]) -> Result<Value> {
        let mut form = vec![
            ("grant_type".to_owned(), "client_credentials".to_owned()),
            ("response_type".to_owned(), "client_token".to_owned()),
        ];

        if !domains.is_empty() {
            form.push(("domains[]".to_owned(), domains.join(",")));
        }

        self.oauth_request(form).await
    }
}
