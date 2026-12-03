//! Every PayPal REST API group, as `impl PayPalClient` blocks (the PHP `Traits\PayPalAPI`).

mod billing;
mod disputes;
mod invoicing;
mod orders;
mod partners;
mod payments;
mod payouts;
mod reporting;
mod tracking;
mod vault;
mod webhooks;

pub use disputes::{MAX_EVIDENCE_FILE_BYTES, MAX_EVIDENCE_TOTAL_BYTES, evidence_mime_type};
pub use invoicing::InvoiceMessage;
pub use partners::MerchantApplication;

/// Format an instant as PayPal expects: `2026-12-02T10:00:00Z` (Carbon's `toIso8601ZuluString`).
#[must_use]
pub fn zulu(timestamp: jiff::Timestamp) -> String {
    timestamp.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}
