//! PayPal REST API client for [Laravel Rust](https://laravel.com/rust), the counterpart of the
//! PHP package `srmklive/paypal`.
//!
//! The crate has two layers:
//!
//! - The **core** ([`PayPalClient`], the builders, [`WebhookEvent`], [`Error`]) does not depend on
//!   any framework and compiles with `--no-default-features`. It covers every API group of the
//!   PHP package: orders, payments, subscriptions, plans, products, invoices, payouts, disputes,
//!   trackers, webhooks, vault tokens, reporting, identity, partner referrals, billing agreements
//!   and web profiles, plus webhook signature checks and classic IPN verification.
//! - The **`laravel` feature** (on by default) adds [`integration`]: the `paypal` config section,
//!   the [`PayPalServiceProvider`] and the [`PayPalWebhook`] handler, which verifies webhooks and
//!   dispatches [`WebhookEvent`] as a Laravel Rust event.
//!
//! Money is always a decimal string ([`Amount`], [`Money`]), never a float. Client secrets and
//! access tokens never appear in `Debug` output or errors.

pub mod amount;
pub mod api;
pub mod builders;
mod client;
pub mod config;
mod error;
pub mod experience;
pub mod ipn;
pub mod retry;
pub mod testing;
pub mod transport;
pub mod types;
pub mod webhook;

#[cfg(feature = "laravel")]
pub mod integration;

pub use amount::{Amount, IntoDecimal, Money};
pub use api::{InvoiceMessage, MerchantApplication};
pub use builders::{BillingPlanBuilder, InvoiceSearchFilters, PlanPricingUpdate, SubscriptionBuilder};
pub use client::{
    AccessToken, PARTNER_ATTRIBUTION_HEADER, PayPalClient, PayPalClientBuilder, REQUEST_ID_HEADER,
    generate_idempotency_key,
};
pub use config::{Credentials, Mode, PayPalConfig};
pub use error::{ApiError, Error, Result, TransportError, TransportErrorKind};
pub use experience::{ExperienceContext, PaymentSource, StoredCredential};
pub use ipn::IpnStatus;
pub use retry::RetryPolicy;
pub use types::{
    AmountWithBreakdown, Authorization, Capture, CreateOrderRequest, Link, Order, PurchaseUnit, PurchaseUnitRequest,
    Refund, Subscription,
};
pub use webhook::{WebhookEvent, WebhookHeaders};

pub use rust_decimal::Decimal;

#[cfg(feature = "laravel")]
pub use integration::{PayPalSection, PayPalServiceProvider, PayPalWebhook, paypal};
