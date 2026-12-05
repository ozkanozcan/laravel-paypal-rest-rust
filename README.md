# laravel-paypal-rest

> Part of **OzSuite**, open-source packages for Laravel Rust by Özkan Özcan. A community package, not an official Laravel package. See [all OzSuite packages](https://github.com/ozkanozcan/laravel-rust-packages).

The PayPal REST API for [Laravel Rust](https://laravel.com/rust): orders, payments, subscriptions, invoices, payouts,
disputes, webhooks and more, with a standalone async client you can use without the framework.

It is the Laravel Rust counterpart of [`srmklive/paypal`](https://github.com/blendbyte/laravel-paypal), created by
Raza Mehdi and maintained by [Blendbyte](https://www.blendbyte.com). Method names follow the PHP package in
snake_case (`createOrder()` is `create_order()`), and the configuration reads the same `PAYPAL_*` variables. The crate
is called `laravel-paypal-rest` because `laravel-paypal` is taken on crates.io.

> **Beta notice.** Laravel Rust (`laravel-rust` 0.1.x and 0.2.x) is in beta and its API may change before 1.0. All framework
> code in this crate lives in the `integration` module behind the `laravel` feature, so a framework change only
> touches that layer. The PayPal client does not depend on the framework.

This package is not affiliated with or endorsed by PayPal, Inc. "PayPal" is a trademark of PayPal, Inc.

## Installation

```shell
cargo add laravel-paypal-rest
```

Use only the client, without Laravel Rust:

```shell
cargo add laravel-paypal-rest --no-default-features
```

## Register the provider

Laravel Rust has no package auto-discovery. Add the provider in `src/app.rs`:

```rust
use laravel::Application;
use laravel_paypal_rest::PayPalServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PayPalServiceProvider);
})
```

The provider registers the `paypal` config section and a `PayPalClient` singleton. Resolve it with
`laravel_paypal_rest::paypal().await?` (the `PayPal` facade), `Inject<PayPalClient>`, or
`laravel::resolve::<PayPalClient>().await?`. The singleton shares one connection pool and one cached access token.

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `PAYPAL_MODE` | `sandbox` | `sandbox` or `live` (anything else is `live`, like the PHP package) |
| `PAYPAL_SANDBOX_CLIENT_ID` | | Sandbox REST app client id |
| `PAYPAL_SANDBOX_CLIENT_SECRET` | | Sandbox client secret |
| `PAYPAL_SANDBOX_APP_ID` | `APP-80W284485P519543T` | Sandbox app id (fixed by PayPal) |
| `PAYPAL_LIVE_CLIENT_ID` | | Live client id |
| `PAYPAL_LIVE_CLIENT_SECRET` | | Live client secret |
| `PAYPAL_LIVE_APP_ID` | | Live app id (`APP-...`) |
| `PAYPAL_PAYMENT_ACTION` | `Sale` | Default intent: `Sale` (`CAPTURE`) or `Authorization` (`AUTHORIZE`) |
| `PAYPAL_CURRENCY` | `USD` | Currency of the amount helpers |
| `PAYPAL_NOTIFY_URL` | | Default notification URL |
| `PAYPAL_LOCALE` | `en_US` | Sent as `Accept-Language` |
| `PAYPAL_VALIDATE_SSL` | `true` | Validate TLS certificates |
| `PAYPAL_TIMEOUT` | `30` | Total request timeout in seconds |
| `PAYPAL_CONNECT_TIMEOUT` | `10` | Connect timeout in seconds |
| `PAYPAL_MAX_RETRIES` | `2` | Retries on 5xx, 429 and connection errors (0 disables) |
| `PAYPAL_WEBHOOK_ID` | | Webhook id used to verify incoming webhooks |
| `PAYPAL_WEBHOOK_VERIFICATION` | `api` | `api` (verify-webhook-signature) or `local` |
| `PAYPAL_API_URL` | | Base URL override for proxies and tests |

Override single fields in `src/app.rs` with `config.section_mut::<PayPalSection>().max_retries = 0`.

## Usage

```rust
use laravel_paypal_rest::{CreateOrderRequest, Money, PurchaseUnitRequest};

let paypal = laravel_paypal_rest::paypal().await?;

let order = paypal
    .create_order(&CreateOrderRequest::capture().purchase_unit(
        PurchaseUnitRequest::new(Money::parse("19.99", "USD")?).reference_id("cart-42"),
    ))
    .await?;

// Send the buyer to order.approve_link(), then capture:
let order = paypal
    .with_idempotency_key(None)
    .capture_payment_order(&order.id, None)
    .await?;

let capture_id = order.capture_id();
```

Bodies take anything `Serialize`: the typed structs, or `serde_json::json!` for the large PayPal objects. Common
responses are typed (`Order`, `Capture`, `Authorization`, `Refund`, `Subscription`) and keep unmodelled fields in
`extra`; the others are `serde_json::Value`. Calls that PayPal answers with `204 No Content` return `()`.

### Handles

The PHP setters return a new handle and leave the original unchanged, so concurrent requests never share state:

```rust
let eur = paypal.with_currency("EUR")?;                 // setCurrency()
let page = paypal.with_page(2).with_page_size(50);       // setCurrentPage(), setPageSize()
let partner = paypal.with_partner_attribution_id("BN");  // setPartnerAttributionId()
let once = paypal.with_idempotency_key(None);            // withIdempotencyKey(), UUID v4
let custom = paypal.with_header("Prefer", "return=representation");
```

### Errors and retries

Every call returns `laravel_paypal_rest::Result`. API errors are `Error::Api` with PayPal's details:

```rust
match paypal.capture_payment_order(&id, None).await {
    Err(error) if error.api().and_then(|api| api.issue()) == Some("INSTRUMENT_DECLINED") => { /* ask for another card */ }
    Err(error) => tracing::error!(debug_id = ?error.api().and_then(|api| api.debug_id()), "{error}"),
    Ok(order) => { /* ... */ }
}
```

Requests are retried on 5xx, 429 and connection errors with exponential backoff (500 ms, 1 s, 2 s ...). `POST` and
`PATCH` are only retried with an idempotency key, so a retry can never capture or pay twice. Access tokens are cached,
refreshed before they expire, and refreshed once after a `401`.

### Money

Amounts are decimal strings, never floats. Methods that take an amount accept `Decimal`, integers or decimal strings
and format them for the handle's currency (`JPY`, `HUF` and `TWD` have no decimals):

```rust
use laravel_paypal_rest::{Amount, Decimal, Money};

Money::parse("10.5", "USD")?;          // {"currency_code":"USD","value":"10.50"}
Money::from_minor(1999, "EUR");        // 19.99
Amount::format(Decimal::new(1005, 1), "JPY"); // "101"
paypal.refund_captured_payment(&capture_id, "INV-1", "5.25", "Sorry").await?;
```

### Payment sources and experience context

```rust
use laravel_paypal_rest::{ExperienceContext, PaymentSource, StoredCredential};

let source = PaymentSource::new()
    .paypal(serde_json::json!({}))
    .experience_context(
        ExperienceContext::new()
            .brand_name("Acme")
            .user_action("PAY_NOW")
            .return_and_cancel_url("https://acme.test/ok", "https://acme.test/cancel"),
    );

let order = paypal.create_order_with_payment_source(&body, &source).await?;
```

The context and `StoredCredential` are filtered to the fields each payment method accepts, as in the PHP helpers.
Cards support `card_billing_address`, `card_vaulting` and `card_verification`; `send_payment_method_request` vaults a
source as a payment or setup token.

### Subscriptions

```rust
use laravel_paypal_rest::{BillingPlanBuilder, SubscriptionBuilder};

let subscription = SubscriptionBuilder::new()
    .add_product("Demo Product", "Demo Product", "SERVICE", "SOFTWARE")
    .add_plan_trial_pricing("DAY", 7, "0", 1)
    .add_monthly_plan("Demo Plan", "Demo Plan", "30", 0)
    .add_setup_fee("9.99")
    .setup_subscription(&paypal, "John Doe", "john@example.com", None)
    .await?;

let plan = BillingPlanBuilder::make()
    .for_product("PROD-XXCD1234QWER65782")
    .named("Pro", "Pro plan")
    .trial_monthly("0", 1)
    .monthly("9.99", 0)
    .with_tax("8.875", false)
    .create(&paypal)
    .await?;
```

`PlanPricingUpdate` changes a plan's prices and finds the billing cycle sequences for you.

### Invoice search

```rust
use laravel_paypal_rest::InvoiceSearchFilters;

let results = paypal
    .search_invoices(
        &InvoiceSearchFilters::new()
            .recipient_email("bill-me@example.com")
            .status(&["PAID", "SENT"])
            .date_range("2026-01-01", "2026-01-31", "invoice_date"),
    )
    .await?;
```

## Webhooks

Mount the handler on a route outside the `web` group (PayPal sends no CSRF token):

```rust
// src/routes/api.rs
route.post("/paypal/webhook", laravel_paypal_rest::PayPalWebhook::handler);
```

It verifies the signature with `PAYPAL_WEBHOOK_ID` (through PayPal's API, or locally with
`PAYPAL_WEBHOOK_VERIFICATION=local`) and dispatches a `WebhookEvent`. Listen for it like any Laravel Rust event:

```rust
use laravel::event::{Event, listener};
use laravel_paypal_rest::WebhookEvent;

#[listener]
async fn on_paypal(event: Event<WebhookEvent>) -> laravel::Result<()> {
    if event.is("PAYMENT.CAPTURE.COMPLETED") {
        let capture: laravel_paypal_rest::Capture = event.resource_as()?;
        // mark the order paid
    }

    Ok(())
}
```

The handler answers `405` (not `POST`), `413` (body over 1 MiB), `400` (not JSON or missing signature headers), `401`
(signature rejected), `500` (no webhook id, verification call failed, or a listener error, so PayPal retries) and `200`.
Use `PayPalWebhook::new(id).verify(&request, &client)` to verify inside your own handler.

Without the framework, call `paypal.verify_webhook(&headers, webhook_id, raw_body)` or
`paypal.verify_webhook_locally(...)`. The raw body is sent to PayPal byte for byte, because re-encoding it breaks the
signature. Local verification checks that the certificate URL is `https` on a PayPal host, never follows redirects,
caches the certificate and accepts `SHA256withRSA` signatures.

Classic IPN messages are verified with `paypal.verify_ipn(raw_body)`, which posts them back to PayPal and returns
`IpnStatus::Verified` or `IpnStatus::Invalid`.

## API coverage

| Group | Methods |
| --- | --- |
| Orders v2 | `create_order`, `create_order_with_payment_source`, `show_order_details`, `update_order`, `confirm_order`, `setup_order_confirmation`, `authorize_payment_order`, `capture_payment_order`, `add_tracking_for_order`, `update_tracking_for_order`, `cancel_tracking_for_order` |
| Payments v2 | authorizations (`show`, `capture`, `reauthorize`, `void`), captures (`show`, `refund`, `refund in full`), `show_refund_details`, `find_eligible_payment_methods` |
| Subscriptions | create, update, show, activate, reactivate, cancel, suspend, `is_subscription_active`, capture, revise, transactions, `SubscriptionBuilder` |
| Billing plans | create, list, list for product, update, show, activate, deactivate, pricing schemes, `BillingPlanBuilder`, `PlanPricingUpdate` |
| Catalog products | create, list, update, show |
| Invoicing v2 | invoices (create, list, send, remind, cancel, payments, refunds, QR code, next number, show, update, delete), templates, search with `InvoiceSearchFilters` |
| Webhooks | create, list, update, show, delete, event types, events (list, show, resend, simulate), signature verification (API and local) |
| Payouts | batch payouts, payout items, cancel unclaimed, referenced payouts |
| Disputes | list, show, update, acknowledge return, evidence and appeal uploads, supporting info, offers, escalate, accept claim, sandbox status and settlement, messages |
| Tracking | batch, add, list, update, show |
| Partner referrals | create, show, seller tracking, seller status, merchant credentials |
| Identity | userinfo, SCIM users, merchant applications, account properties, client token, Fastlane client token |
| Reporting | transactions (filters, date range, type, status, single transaction), balances |
| Vault v3 | payment tokens, setup tokens, `send_payment_method_request` |
| Billing agreements | agreement tokens, agreements (create, update, show, cancel) |
| Web profiles | list, create, update, patch, show, delete |

`paypal.send_raw(method, path, body)` reaches any endpoint that is not wrapped yet.

## Feature flags

| Feature | Default | Adds |
| --- | --- | --- |
| `laravel` | on | `PayPalSection`, `PayPalServiceProvider`, `paypal()`, `PayPalWebhook` |
| `local-verify` | on | `verify_webhook_locally` (adds `rustls-webpki`, `rustls-pki-types`, `crc32fast`) |

## Testing

`testing::MockPayPalClient` is the counterpart of the PHP `MockPayPalClient`: queue responses, get a ready client with
a fake token, and assert on the recorded requests.

```rust
use laravel_paypal_rest::testing::MockPayPalClient;
use serde_json::json;

let mock = MockPayPalClient::new();
mock.add_response(json!({ "id": "5O190127TN364715T", "status": "CREATED" }), 201);

let paypal = mock.mock_provider()?;
paypal.show_order_details("5O190127TN364715T", &[]).await?;

assert_eq!(mock.last_request().unwrap().path(), "/v2/checkout/orders/5O190127TN364715T");
```

In a Laravel Rust test, `laravel::event::fake()` records the `WebhookEvent`s the handler dispatches. The crate's own
tests use a local mock server and never call PayPal.

## OzSuite packages

OzSuite is a family of open-source packages for Laravel Rust, maintained by Özkan Özcan. The full, up-to-date list lives at [ozkanozcan/laravel-rust-packages](https://github.com/ozkanozcan/laravel-rust-packages).

## Support and custom work

This package is built and maintained by [Özkan Özcan](https://ozkanozcan.com). See it running in the
[live demo](https://rustdemo.ozkanozcan.com).

Need a fix sooner, a custom feature, a port of another Laravel package, or a project moved to Laravel Rust?
[Hire me](https://ozkanozcan.com/laravel-rust/?utm_source=github&utm_medium=readme&utm_campaign=laravel-paypal-rest-rust): I reply within one working day.

## License

MIT. See [LICENSE](LICENSE). The original PHP package's license is kept in [NOTICE](NOTICE).
