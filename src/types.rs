//! Typed request and response bodies for the most common PayPal objects.
//!
//! Every response type keeps the fields it does not model in `extra`, so nothing PayPal sends is
//! lost. Less common objects are plain [`serde_json::Value`]s.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::amount::Money;

/// A HATEOAS link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The target URL.
    pub href: String,
    /// The relation: `self`, `approve`, `payer-action`, `capture`, `up` ...
    pub rel: String,
    /// The HTTP method.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

fn find_link<'a>(links: &'a [Link], rels: &[&str]) -> Option<&'a str> {
    rels.iter()
        .find_map(|rel| links.iter().find(|link| link.rel == *rel))
        .map(|link| link.href.as_str())
}

/// An amount with an optional breakdown (item total, shipping, tax, discount).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AmountWithBreakdown {
    /// Currency code.
    pub currency_code: String,
    /// Decimal string.
    pub value: String,
    /// The breakdown object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakdown: Option<Value>,
}

impl From<Money> for AmountWithBreakdown {
    fn from(money: Money) -> Self {
        Self {
            currency_code: money.currency_code,
            value: money.value,
            breakdown: None,
        }
    }
}

/// One purchase unit of a [`CreateOrderRequest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PurchaseUnitRequest {
    /// The total amount.
    pub amount: AmountWithBreakdown,
    /// Your id for this unit (required with several units).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_id: Option<String>,
    /// Purchase description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Your custom id, returned in webhooks and reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_id: Option<String>,
    /// Your invoice id; PayPal rejects duplicates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invoice_id: Option<String>,
    /// Statement descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft_descriptor: Option<String>,
    /// Line items.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Value>,
    /// Shipping details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shipping: Option<Value>,
    /// Anything else (payee, payment_instruction ...).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl PurchaseUnitRequest {
    /// A purchase unit for `amount`.
    #[must_use]
    pub fn new(amount: impl Into<AmountWithBreakdown>) -> Self {
        Self {
            amount: amount.into(),
            reference_id: None,
            description: None,
            custom_id: None,
            invoice_id: None,
            soft_descriptor: None,
            items: Vec::new(),
            shipping: None,
            extra: Map::new(),
        }
    }

    /// Set the reference id.
    #[must_use]
    pub fn reference_id(mut self, id: impl Into<String>) -> Self {
        self.reference_id = Some(id.into());
        self
    }

    /// Set the description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set the custom id.
    #[must_use]
    pub fn custom_id(mut self, id: impl Into<String>) -> Self {
        self.custom_id = Some(id.into());
        self
    }

    /// Set the invoice id.
    #[must_use]
    pub fn invoice_id(mut self, id: impl Into<String>) -> Self {
        self.invoice_id = Some(id.into());
        self
    }

    /// Add a line item.
    #[must_use]
    pub fn item(mut self, item: Value) -> Self {
        self.items.push(item);
        self
    }
}

/// The body of `POST /v2/checkout/orders`.
///
/// See <https://developer.paypal.com/docs/api/orders/v2/#orders_create>.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateOrderRequest {
    /// `CAPTURE` or `AUTHORIZE`.
    pub intent: String,
    /// The purchase units (at least one).
    pub purchase_units: Vec<PurchaseUnitRequest>,
    /// The payment source, with its experience context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payment_source: Option<Value>,
    /// Anything else.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl CreateOrderRequest {
    /// An order with the given intent (`CAPTURE` or `AUTHORIZE`).
    #[must_use]
    pub fn new(intent: impl Into<String>) -> Self {
        Self {
            intent: intent.into(),
            purchase_units: Vec::new(),
            payment_source: None,
            extra: Map::new(),
        }
    }

    /// An order captured right after approval.
    #[must_use]
    pub fn capture() -> Self {
        Self::new("CAPTURE")
    }

    /// An order authorized after approval and captured later.
    #[must_use]
    pub fn authorize() -> Self {
        Self::new("AUTHORIZE")
    }

    /// Add a purchase unit.
    #[must_use]
    pub fn purchase_unit(mut self, unit: PurchaseUnitRequest) -> Self {
        self.purchase_units.push(unit);
        self
    }

    /// Set the payment source.
    #[must_use]
    pub fn payment_source(mut self, source: Value) -> Self {
        self.payment_source = Some(source);
        self
    }
}

/// Captures, authorizations and refunds of a purchase unit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaymentCollection {
    /// Captures.
    #[serde(default)]
    pub captures: Vec<Capture>,
    /// Authorizations.
    #[serde(default)]
    pub authorizations: Vec<Authorization>,
    /// Refunds.
    #[serde(default)]
    pub refunds: Vec<Refund>,
}

/// A purchase unit of an [`Order`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PurchaseUnit {
    /// Reference id.
    #[serde(default)]
    pub reference_id: Option<String>,
    /// Amount.
    #[serde(default)]
    pub amount: Option<AmountWithBreakdown>,
    /// Custom id.
    #[serde(default)]
    pub custom_id: Option<String>,
    /// Invoice id.
    #[serde(default)]
    pub invoice_id: Option<String>,
    /// Payments made for this unit.
    #[serde(default)]
    pub payments: Option<PaymentCollection>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An Orders v2 order.
///
/// See <https://developer.paypal.com/docs/api/orders/v2/#orders_get>.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Order {
    /// Order id.
    #[serde(default)]
    pub id: String,
    /// `CAPTURE` or `AUTHORIZE`.
    #[serde(default)]
    pub intent: Option<String>,
    /// `CREATED`, `SAVED`, `APPROVED`, `VOIDED`, `COMPLETED`, `PAYER_ACTION_REQUIRED`.
    #[serde(default)]
    pub status: Option<String>,
    /// Purchase units.
    #[serde(default)]
    pub purchase_units: Vec<PurchaseUnit>,
    /// Payer details.
    #[serde(default)]
    pub payer: Option<Value>,
    /// Payment source details.
    #[serde(default)]
    pub payment_source: Option<Value>,
    /// Links.
    #[serde(default)]
    pub links: Vec<Link>,
    /// Creation time.
    #[serde(default)]
    pub create_time: Option<String>,
    /// Update time.
    #[serde(default)]
    pub update_time: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Order {
    /// Where to send the buyer: the `payer-action` link, else the `approve` link.
    #[must_use]
    pub fn approve_link(&self) -> Option<&str> {
        find_link(&self.links, &["payer-action", "approve"])
    }

    /// The first capture of the first purchase unit (`getCaptureIdFromOrder()`).
    #[must_use]
    pub fn capture(&self) -> Option<&Capture> {
        self.purchase_units.first()?.payments.as_ref()?.captures.first()
    }

    /// The first capture id of the first purchase unit (`getCaptureIdFromOrder()`).
    #[must_use]
    pub fn capture_id(&self) -> Option<&str> {
        self.capture().map(|capture| capture.id.as_str())
    }

    /// The first authorization id of the first purchase unit.
    #[must_use]
    pub fn authorization_id(&self) -> Option<&str> {
        self.purchase_units
            .first()?
            .payments
            .as_ref()?
            .authorizations
            .first()
            .map(|authorization| authorization.id.as_str())
    }

    /// Whether the order status is `COMPLETED`.
    #[must_use]
    pub fn is_completed(&self) -> bool {
        self.status.as_deref() == Some("COMPLETED")
    }
}

/// A captured payment.
///
/// See <https://developer.paypal.com/docs/api/payments/v2/#captures_get>.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Capture {
    /// Capture id.
    #[serde(default)]
    pub id: String,
    /// `COMPLETED`, `DECLINED`, `PARTIALLY_REFUNDED`, `PENDING`, `REFUNDED`, `FAILED`.
    #[serde(default)]
    pub status: Option<String>,
    /// Captured amount.
    #[serde(default)]
    pub amount: Option<Money>,
    /// Whether this was the final capture.
    #[serde(default)]
    pub final_capture: Option<bool>,
    /// Invoice id.
    #[serde(default)]
    pub invoice_id: Option<String>,
    /// Custom id.
    #[serde(default)]
    pub custom_id: Option<String>,
    /// Links.
    #[serde(default)]
    pub links: Vec<Link>,
    /// Creation time.
    #[serde(default)]
    pub create_time: Option<String>,
    /// Update time.
    #[serde(default)]
    pub update_time: Option<String>,
    /// Everything else (seller_protection, seller_receivable_breakdown ...).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An authorized payment.
///
/// See <https://developer.paypal.com/docs/api/payments/v2/#authorizations_get>.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Authorization {
    /// Authorization id.
    #[serde(default)]
    pub id: String,
    /// `CREATED`, `CAPTURED`, `DENIED`, `PARTIALLY_CAPTURED`, `VOIDED`, `PENDING`.
    #[serde(default)]
    pub status: Option<String>,
    /// Authorized amount.
    #[serde(default)]
    pub amount: Option<Money>,
    /// When the authorization expires.
    #[serde(default)]
    pub expiration_time: Option<String>,
    /// Links.
    #[serde(default)]
    pub links: Vec<Link>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A refund.
///
/// See <https://developer.paypal.com/docs/api/payments/v2/#refunds_get>.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Refund {
    /// Refund id.
    #[serde(default)]
    pub id: String,
    /// `CANCELLED`, `FAILED`, `PENDING`, `COMPLETED`.
    #[serde(default)]
    pub status: Option<String>,
    /// Refunded amount.
    #[serde(default)]
    pub amount: Option<Money>,
    /// Invoice id.
    #[serde(default)]
    pub invoice_id: Option<String>,
    /// Note to the payer.
    #[serde(default)]
    pub note_to_payer: Option<String>,
    /// Links.
    #[serde(default)]
    pub links: Vec<Link>,
    /// Creation time.
    #[serde(default)]
    pub create_time: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A subscription.
///
/// See <https://developer.paypal.com/docs/api/subscriptions/v1/#subscriptions_get>.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    /// Subscription id (`I-...`).
    #[serde(default)]
    pub id: String,
    /// Plan id.
    #[serde(default)]
    pub plan_id: Option<String>,
    /// `APPROVAL_PENDING`, `APPROVED`, `ACTIVE`, `SUSPENDED`, `CANCELLED`, `EXPIRED`.
    #[serde(default)]
    pub status: Option<String>,
    /// When the status last changed.
    #[serde(default)]
    pub status_update_time: Option<String>,
    /// Start time.
    #[serde(default)]
    pub start_time: Option<String>,
    /// Quantity, a decimal string.
    #[serde(default)]
    pub quantity: Option<String>,
    /// Custom id.
    #[serde(default)]
    pub custom_id: Option<String>,
    /// Subscriber details.
    #[serde(default)]
    pub subscriber: Option<Value>,
    /// Billing details (next billing time, last payment, failed payments).
    #[serde(default)]
    pub billing_info: Option<Value>,
    /// Links.
    #[serde(default)]
    pub links: Vec<Link>,
    /// Creation time.
    #[serde(default)]
    pub create_time: Option<String>,
    /// Everything else.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Subscription {
    /// The `approve` link the subscriber must visit.
    #[must_use]
    pub fn approve_link(&self) -> Option<&str> {
        find_link(&self.links, &["approve"])
    }

    /// Whether the status is `ACTIVE`.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.status.as_deref() == Some("ACTIVE")
    }
}
