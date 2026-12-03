//! A Laravel Rust application that receives PayPal webhooks and listens for the
//! [`WebhookEvent`] the handler dispatches.
//!
//! ```shell
//! PAYPAL_SANDBOX_CLIENT_ID=... PAYPAL_SANDBOX_CLIENT_SECRET=... PAYPAL_WEBHOOK_ID=... \
//!     cargo run --example laravel_webhook
//! ```
//!
//! In a real application the provider is registered in `src/app.rs`, the route in
//! `src/routes/api.rs`, and the listener anywhere in the app crate (listeners are discovered).

use laravel::Application;
use laravel::event::Event;
use laravel_paypal_rest::{PayPalServiceProvider, PayPalWebhook, WebhookEvent};

async fn on_paypal_event(event: Event<WebhookEvent>) {
    if event.is("PAYMENT.CAPTURE.COMPLETED") {
        tracing::info!(capture = event.resource_id(), "PayPal capture completed");
    }
}

fn main() {
    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(PayPalServiceProvider);
        })
        .with_events(|events, _| {
            events.listen(on_paypal_event);
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.post("/paypal/webhook", PayPalWebhook::handler);
            });
        })
        .create();

    let _ = app;
}
