//! The Laravel Rust integration, behind the `laravel` feature.
//!
//! Everything that touches the framework's API lives in this module so beta changes stay local.
//! The core ([`crate::PayPalClient`] and friends) never depends on it.

mod config;
mod provider;
mod webhook;

pub use config::PayPalSection;
pub use provider::{PayPalServiceProvider, paypal};
pub use webhook::PayPalWebhook;
