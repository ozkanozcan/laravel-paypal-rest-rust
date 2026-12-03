//! Create a PayPal order, print the approval link, and capture it after approval.
//!
//! ```shell
//! PAYPAL_SANDBOX_CLIENT_ID=... PAYPAL_SANDBOX_CLIENT_SECRET=... cargo run --example checkout
//! PAYPAL_SANDBOX_CLIENT_ID=... PAYPAL_SANDBOX_CLIENT_SECRET=... cargo run --example checkout -- <order-id>
//! ```
//!
//! Without an order id the example creates an order; with one it captures it.

use laravel_paypal_rest::{
    CreateOrderRequest, ExperienceContext, Money, PayPalClient, PayPalConfig, PaymentSource, PurchaseUnitRequest,
};
use serde_json::json;

#[tokio::main(flavor = "current_thread")]
async fn main() -> laravel_paypal_rest::Result<()> {
    let config = PayPalConfig::sandbox(
        std::env::var("PAYPAL_SANDBOX_CLIENT_ID").unwrap_or_default(),
        std::env::var("PAYPAL_SANDBOX_CLIENT_SECRET").unwrap_or_default(),
    );
    let paypal = PayPalClient::new(config)?;

    if let Some(order_id) = std::env::args().nth(1) {
        let order = paypal
            .with_idempotency_key(None)
            .capture_payment_order(&order_id, None)
            .await?;

        println!("Order {} is {}", order.id, order.status.as_deref().unwrap_or("-"));
        println!("Capture id: {}", order.capture().map(|c| c.id.as_str()).unwrap_or("-"));

        return Ok(());
    }

    let order = CreateOrderRequest::capture().purchase_unit(
        PurchaseUnitRequest::new(Money::parse("19.99", "USD")?)
            .reference_id("cart-42")
            .description("Laravel Rust T-shirt"),
    );

    let source = PaymentSource::new().paypal(json!({})).experience_context(
        ExperienceContext::new()
            .brand_name("Acme Store")
            .user_action("PAY_NOW")
            .return_and_cancel_url("https://example.com/paypal/return", "https://example.com/paypal/cancel"),
    );

    let created = paypal.create_order_with_payment_source(&order, &source).await?;

    println!("Order {} created", created.id);
    println!("Approve it at: {}", created.approve_link().unwrap_or("-"));

    Ok(())
}
