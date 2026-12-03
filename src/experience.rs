//! Experience context, stored credentials and payment sources (`PayPalExperienceContext` and the
//! payment method token helpers).

use serde_json::{Map, Value, json};

use crate::error::{Error, Result};

const BASE_FIELDS: &[&str] = &[
    "brand_name",
    "locale",
    "shipping_preference",
    "return_url",
    "cancel_url",
];

/// The `experience_context` fields each payment source accepts. Unknown sources get every field.
fn experience_fields(method: &str) -> Option<Vec<&'static str>> {
    let fields: Vec<&'static str> = match method {
        "paypal" => vec![
            "brand_name",
            "locale",
            "shipping_preference",
            "contact_preference",
            "return_url",
            "cancel_url",
            "app_switch_context",
            "landing_page",
            "user_action",
            "payment_method_preference",
            "order_update_callback_config",
        ],
        "venmo" => vec![
            "brand_name",
            "shipping_preference",
            "order_update_callback_config",
            "user_action",
        ],
        "card" | "apple_pay" | "google_pay" => vec!["return_url", "cancel_url"],
        "token" => Vec::new(),
        "crypto" => vec!["locale", "return_url", "cancel_url"],
        "blik" => BASE_FIELDS
            .iter()
            .copied()
            .chain(["consumer_ip", "consumer_user_agent"])
            .collect(),
        "bancontact" | "eps" | "giropay" | "ideal" | "mybank" | "p24" | "sofort" | "trustly" => BASE_FIELDS.to_vec(),
        _ => return None,
    };

    Some(fields)
}

/// The fields a subscription's `application_context` supports.
const SUBSCRIPTION_FIELDS: &[&str] = &[
    "brand_name",
    "locale",
    "shipping_preference",
    "user_action",
    "payment_method",
    "return_url",
    "cancel_url",
];

/// The checkout experience: brand name, return and cancel URLs, shipping callback, locale ...
///
/// Sent as `payment_source.<method>.experience_context` for orders (filtered to the fields the
/// payment source accepts) and as `application_context` for subscriptions.
///
/// See <https://developer.paypal.com/docs/api/orders/v2/#definition-paypal_wallet_experience_context>.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExperienceContext {
    fields: Map<String, Value>,
}

impl ExperienceContext {
    /// An empty context.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Set any field.
    #[must_use]
    pub fn set(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.fields.insert(key.to_owned(), value.into());
        self
    }

    /// The brand name shown on the PayPal page (`setBrandName()`).
    #[must_use]
    pub fn brand_name(self, brand: impl Into<String>) -> Self {
        self.set("brand_name", brand.into())
    }

    /// Return and cancel URLs (`setReturnAndCancelUrl()`).
    #[must_use]
    pub fn return_and_cancel_url(self, return_url: impl Into<String>, cancel_url: impl Into<String>) -> Self {
        self.set("return_url", return_url.into())
            .set("cancel_url", cancel_url.into())
    }

    /// The BCP 47 locale of the PayPal pages, such as `en-US`.
    #[must_use]
    pub fn locale(self, locale: impl Into<String>) -> Self {
        self.set("locale", locale.into())
    }

    /// `GET_FROM_FILE`, `NO_SHIPPING` or `SET_PROVIDED_ADDRESS`.
    #[must_use]
    pub fn shipping_preference(self, preference: impl Into<String>) -> Self {
        self.set("shipping_preference", preference.into())
    }

    /// `CONTINUE` or `PAY_NOW`.
    #[must_use]
    pub fn user_action(self, action: impl Into<String>) -> Self {
        self.set("user_action", action.into())
    }

    /// `LOGIN`, `GUEST_CHECKOUT` or `NO_PREFERENCE`.
    #[must_use]
    pub fn landing_page(self, page: impl Into<String>) -> Self {
        self.set("landing_page", page.into())
    }

    /// `UNRESTRICTED` or `IMMEDIATE_PAYMENT_REQUIRED`.
    #[must_use]
    pub fn payment_method_preference(self, preference: impl Into<String>) -> Self {
        self.set("payment_method_preference", preference.into())
    }

    /// The server-side shipping callback (`setShippingAddressChangeCallback()`).
    ///
    /// PayPal calls `url` when the buyer changes the shipping address or option. `events` are
    /// `SHIPPING_ADDRESS` and/or `SHIPPING_OPTIONS`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for an empty list or another event name.
    pub fn shipping_address_change_callback(self, url: impl Into<String>, events: &[&str]) -> Result<Self> {
        if events.is_empty()
            || events
                .iter()
                .any(|event| !matches!(*event, "SHIPPING_ADDRESS" | "SHIPPING_OPTIONS"))
        {
            return Err(Error::invalid(
                "Callback events must be one or more of: SHIPPING_ADDRESS, SHIPPING_OPTIONS.",
            ));
        }

        let mut unique: Vec<&str> = Vec::new();
        for event in events {
            if !unique.contains(event) {
                unique.push(event);
            }
        }

        Ok(self.set(
            "order_update_callback_config",
            json!({ "callback_url": url.into(), "callback_events": unique }),
        ))
    }

    /// Whether no field is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Every field.
    #[must_use]
    pub fn fields(&self) -> &Map<String, Value> {
        &self.fields
    }

    /// The fields accepted by a payment source (`paypal`, `card`, `venmo` ...).
    #[must_use]
    pub fn for_method(&self, method: &str) -> Map<String, Value> {
        match experience_fields(method) {
            Some(allowed) => self
                .fields
                .iter()
                .filter(|(key, _)| allowed.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            None => self.fields.clone(),
        }
    }

    /// The fields a subscription's `application_context` accepts.
    #[must_use]
    pub fn for_subscription(&self) -> Map<String, Value> {
        self.fields
            .iter()
            .filter(|(key, _)| SUBSCRIPTION_FIELDS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
}

/// Stored credential details for merchant- or customer-initiated payments with a saved
/// payment source (`setStoredPaymentSource()`).
///
/// Shaped per payment source: card and Apple Pay get `payment_initiator`, `payment_type`, `usage`
/// and the previous network transaction reference; PayPal gets `payment_initiator`,
/// `usage_pattern` and `usage`; other sources get nothing.
///
/// See <https://developer.paypal.com/docs/api/orders/v2/#definition-card_stored_credential>.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoredCredential {
    fields: Map<String, Value>,
}

impl StoredCredential {
    /// `initiator`: `CUSTOMER` or `MERCHANT`; `payment_type`: `ONE_TIME`, `RECURRING` or
    /// `UNSCHEDULED`; `usage_pattern`: `IMMEDIATE`, `DEFERRED`, `RECURRING_PREPAID` ...
    #[must_use]
    pub fn new(initiator: &str, payment_type: &str, usage_pattern: &str) -> Self {
        let mut fields = Map::new();
        fields.insert("payment_initiator".to_owned(), initiator.into());
        fields.insert("payment_type".to_owned(), payment_type.into());
        fields.insert("usage_pattern".to_owned(), usage_pattern.into());

        Self { fields }
    }

    /// `FIRST`, `SUBSEQUENT` or `DERIVED`.
    #[must_use]
    pub fn usage(mut self, usage: &str) -> Self {
        self.fields.insert("usage".to_owned(), usage.into());
        self
    }

    /// The previous network transaction reference (card and Apple Pay). Ignored when `id` is empty.
    #[must_use]
    pub fn previous_transaction(
        mut self,
        id: &str,
        date: Option<&str>,
        acquirer_reference_number: Option<&str>,
        network: Option<&str>,
    ) -> Self {
        if id.is_empty() {
            return self;
        }

        let mut reference = Map::new();
        reference.insert("id".to_owned(), id.into());
        for (key, value) in [
            ("date", date),
            ("acquirer_reference_number", acquirer_reference_number),
            ("network", network),
        ] {
            if let Some(value) = value {
                reference.insert(key.to_owned(), value.into());
            }
        }

        self.fields.insert(
            "previous_network_transaction_reference".to_owned(),
            Value::Object(reference),
        );
        self
    }

    /// The fields sent for a payment source, `None` when it does not support stored credentials.
    #[must_use]
    pub fn for_method(&self, method: &str) -> Option<Map<String, Value>> {
        let allowed: &[&str] = match method {
            "card" | "apple_pay" => &[
                "payment_initiator",
                "payment_type",
                "usage",
                "previous_network_transaction_reference",
            ],
            "paypal" => &["payment_initiator", "usage_pattern", "usage"],
            _ => return None,
        };

        Some(
            self.fields
                .iter()
                .filter(|(key, _)| allowed.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        )
    }
}

/// A payment source for orders and the vault (the payment method token helpers).
///
/// ```
/// use laravel_paypal_rest::{ExperienceContext, PaymentSource};
///
/// let source = PaymentSource::new()
///     .paypal(serde_json::json!({}))
///     .experience_context(ExperienceContext::new().brand_name("Acme").return_and_cancel_url("https://a/ok", "https://a/no"));
///
/// let built = source.build();
/// assert_eq!(built["paypal"]["experience_context"]["brand_name"], "Acme");
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PaymentSource {
    sources: Vec<(String, Map<String, Value>)>,
    customer_id: Option<String>,
    experience: ExperienceContext,
    stored: Option<StoredCredential>,
}

impl PaymentSource {
    /// An empty payment source.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the details of a payment method (`setPaymentSourceDetails()`).
    #[must_use]
    pub fn method(mut self, method: &str, details: Value) -> Self {
        let details = match details {
            Value::Object(map) => map,
            _ => Map::new(),
        };

        match self.sources.iter_mut().find(|(name, _)| name == method) {
            Some((_, existing)) => *existing = details,
            None => self.sources.push((method.to_owned(), details)),
        }

        self
    }

    /// A vaulted token (`setTokenSource()`); `token_type` is `BILLING_AGREEMENT`, `SETUP_TOKEN` ...
    #[must_use]
    pub fn token(self, id: &str, token_type: &str) -> Self {
        self.method("token", json!({ "id": id, "type": token_type }))
    }

    /// Card details (`setPaymentSourceCard()`).
    #[must_use]
    pub fn card(self, details: Value) -> Self {
        self.method("card", details)
    }

    /// PayPal wallet details (`setPaymentSourcePayPal()`).
    #[must_use]
    pub fn paypal(self, details: Value) -> Self {
        self.method("paypal", details)
    }

    /// Venmo details (`setPaymentSourceVenmo()`).
    #[must_use]
    pub fn venmo(self, details: Value) -> Self {
        self.method("venmo", details)
    }

    /// Apple Pay details (`setPaymentSourceApplePay()`).
    #[must_use]
    pub fn apple_pay(self, details: Value) -> Self {
        self.method("apple_pay", details)
    }

    /// Google Pay details (`setPaymentSourceGooglePay()`).
    #[must_use]
    pub fn google_pay(self, details: Value) -> Self {
        self.method("google_pay", details)
    }

    /// Pay Upon Invoice details (`setPaymentSourcePayUponInvoice()`).
    #[must_use]
    pub fn pay_upon_invoice(self, details: Value) -> Self {
        self.method("pay_upon_invoice", details)
    }

    fn card_entry(&mut self) -> &mut Map<String, Value> {
        if !self.sources.iter().any(|(name, _)| name == "card") {
            self.sources.push(("card".to_owned(), Map::new()));
        }

        let index = self.sources.iter().position(|(name, _)| name == "card").unwrap_or(0);

        &mut self.sources[index].1
    }

    /// The card's billing address (`setCardBillingAddress()`); empty parts are left out.
    #[must_use]
    pub fn card_billing_address(
        mut self,
        address_line_1: &str,
        admin_area_2: &str,
        admin_area_1: &str,
        postal_code: &str,
        country_code: &str,
        address_line_2: &str,
    ) -> Self {
        let mut address = Map::new();
        for (key, value) in [
            ("address_line_1", address_line_1),
            ("address_line_2", address_line_2),
            ("admin_area_2", admin_area_2),
            ("admin_area_1", admin_area_1),
            ("postal_code", postal_code),
            ("country_code", country_code),
        ] {
            if !value.is_empty() {
                address.insert(key.to_owned(), value.into());
            }
        }

        self.card_entry()
            .insert("billing_address".to_owned(), Value::Object(address));
        self
    }

    fn card_attribute(mut self, key: &str, value: Value) -> Self {
        let card = self.card_entry();
        let attributes = card.entry("attributes").or_insert_with(|| Value::Object(Map::new()));

        if !attributes.is_object() {
            *attributes = Value::Object(Map::new());
        }

        if let Value::Object(attributes) = attributes {
            attributes.insert(key.to_owned(), value);
        }

        self
    }

    /// Save the card in the vault (`setCardVaulting()`), usually with `ON_SUCCESS`.
    #[must_use]
    pub fn card_vaulting(self, store_in_vault: &str) -> Self {
        self.card_attribute("vault", json!({ "store_in_vault": store_in_vault }))
    }

    /// 3D Secure verification (`setCardVerification()`): `SCA_ALWAYS` or `SCA_WHEN_REQUIRED`.
    #[must_use]
    pub fn card_verification(self, method: &str) -> Self {
        self.card_attribute("verification", json!({ "method": method }))
    }

    /// The vault customer (`setCustomerId()` / `setCustomerSource()`).
    #[must_use]
    pub fn customer_id(mut self, id: impl Into<String>) -> Self {
        self.customer_id = Some(id.into());
        self
    }

    /// The experience context sent with the payment source.
    #[must_use]
    pub fn experience_context(mut self, context: ExperienceContext) -> Self {
        self.experience = context;
        self
    }

    /// Stored credential details sent with the payment source (`setStoredPaymentSource()`).
    #[must_use]
    pub fn stored_credential(mut self, credential: StoredCredential) -> Self {
        self.stored = Some(credential);
        self
    }

    /// The vault customer id.
    #[must_use]
    pub fn get_customer_id(&self) -> Option<&str> {
        self.customer_id.as_deref()
    }

    /// The raw payment methods, without experience context (`getPaymentSource()`).
    #[must_use]
    pub fn raw(&self) -> Map<String, Value> {
        self.sources
            .iter()
            .map(|(name, details)| (name.clone(), Value::Object(details.clone())))
            .collect()
    }

    /// Whether nothing is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty() && self.experience.is_empty() && self.stored.is_none()
    }

    /// The `payment_source` object for orders.
    ///
    /// The experience context and stored credential go into the first payment method, or into
    /// `paypal` when none is set, filtered to the fields that method accepts.
    #[must_use]
    pub fn build(&self) -> Map<String, Value> {
        let mut sources = self.sources.clone();

        if !self.experience.is_empty() || self.stored.is_some() {
            if sources.is_empty() {
                sources.push(("paypal".to_owned(), Map::new()));
            }

            let (method, details) = &mut sources[0];
            let context = self.experience.for_method(method);

            if !context.is_empty() {
                details.insert("experience_context".to_owned(), Value::Object(context));
            }

            if let Some(stored) = self.stored.as_ref().and_then(|stored| stored.for_method(method)) {
                details.insert("stored_credential".to_owned(), Value::Object(stored));
            }
        }

        sources
            .into_iter()
            .map(|(name, details)| (name, Value::Object(details)))
            .collect()
    }

    /// The body of a payment or setup token request: `payment_source` and `customer`.
    #[must_use]
    pub fn token_payload(&self) -> Value {
        let mut payload = Map::new();
        let source = self.raw();

        if !source.is_empty() {
            payload.insert("payment_source".to_owned(), Value::Object(source));
        }

        if let Some(id) = &self.customer_id {
            payload.insert("customer".to_owned(), json!({ "id": id }));
        }

        Value::Object(payload)
    }
}
