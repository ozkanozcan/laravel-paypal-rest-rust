# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/) (0.x releases may change the API between minor versions).

## [0.1.4] - 2026-12-25

### Changed

- Accept Laravel Rust 0.5 as well as 0.1.4 to 0.4 (`laravel-rust = ">=0.1.4, <0.6"`). No code changes; the package builds
  and its tests pass on 0.5.

## [0.1.3] - 2026-12-18

### Changed

- The `laravel` feature now accepts Laravel Rust 0.4 as well as 0.1 to 0.3 (`laravel-rust = ">=0.1.4, <0.5"`). No
  code changes; the package builds and its tests pass on 0.4.

## [0.1.2] - 2026-12-09

### Changed

- The `laravel` feature now accepts Laravel Rust 0.3 as well as 0.1 and 0.2 (`laravel-rust = ">=0.1, <0.4"`). No
  code changes; the package builds and its tests pass on 0.3.

## [0.1.1] - 2026-12-05

### Changed

- The `laravel` feature now accepts Laravel Rust 0.2 as well as 0.1 (`laravel-rust = ">=0.1.4, <0.3"`). No code
  changes; the package builds and its tests pass on both lines.

## [0.1.0] - 2026-12-03

### Added

- `PayPalClient`, an async PayPal REST client with the configuration of `srmklive/paypal` (`PayPalConfig`: mode,
  sandbox and live credentials, app id, currency, locale, TLS validation, timeouts, retries, payment action, notify
  URL, webhook id, base URL override).
- OAuth2 client credentials: the access token is fetched on first use, cached, shared by clones and concurrent tasks,
  refreshed 60 seconds before it expires, and refreshed once after a `401`.
- `RetryPolicy`: retries on 5xx, 429 (honouring `Retry-After` up to 10 seconds) and connection errors, with
  exponential backoff. `POST` and `PATCH` are only retried with a `PayPal-Request-Id`.
- Typed errors: `ApiError` with status, PayPal `name`, `message`, `debug_id` (body or `PayPal-Debug-Id` header),
  `details`, `issue` and `information_link`; `TransportError`, `Decode`, `Config`, `InvalidArgument`. Secrets never
  appear in errors or `Debug` output.
- `Amount` and `Money`: decimal strings via `rust_decimal`, zero-decimal currencies (HUF, JPY, TWD), tax percentages.
- Every API group of the PHP package: orders (+ payment source helpers), authorizations, captures, refunds, eligible
  payment methods, subscriptions, billing plans (+ pricing schemes), catalog products, invoices, invoice templates,
  invoice search, webhooks, webhook events, webhook signature verification, payouts, referenced payouts, disputes and
  dispute actions (multipart evidence upload with file checks), trackers, partner referrals, identity, reporting,
  payment method tokens, billing agreements and web experience profiles. `send_raw` reaches any other endpoint.
- Typed `CreateOrderRequest`, `Order`, `Capture`, `Authorization`, `Refund` and `Subscription`.
- `ExperienceContext`, `StoredCredential` and `PaymentSource`, filtered per payment method like the PHP helpers.
- Builders: `BillingPlanBuilder`, `SubscriptionBuilder` (product, plan and subscription in one call),
  `PlanPricingUpdate` and `InvoiceSearchFilters`.
- `WebhookEvent`, `WebhookHeaders`, verification through `verify-webhook-signature` (raw body sent byte for byte) and
  local verification (`local-verify` feature: CRC32 + RSA-SHA256, certificate host allowlist, no redirects,
  certificate cache).
- Classic IPN verification (`verify_ipn`).
- `testing::MockPayPalClient`, a recording transport with queued responses, and the `Transport` trait for custom
  HTTP stacks.
- Laravel Rust integration (`laravel` feature): the `PayPalSection` config section (`PAYPAL_*` variables),
  `PayPalServiceProvider` with a `PayPalClient` singleton, the `paypal()` helper, and `PayPalWebhook`, a route handler
  that verifies webhooks and dispatches `WebhookEvent` as a Laravel Rust event.
