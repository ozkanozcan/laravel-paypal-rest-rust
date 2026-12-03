use std::fmt;

use ::laravel::config::Section;
use ::laravel::time::ExactDuration;

use crate::config::{Credentials, Mode, PayPalConfig, SANDBOX_APP_ID, normalize_payment_action, redact};

/// The `paypal` configuration section, read from the same environment variables as the PHP
/// package's `config/paypal.php`.
///
/// Override single fields in `src/app.rs` with
/// `config.section_mut::<PayPalSection>().max_retries = 0`.
#[derive(Clone, Section)]
pub struct PayPalSection {
    /// `sandbox` or `live`; anything else is treated as `live`, like the PHP package.
    #[env("PAYPAL_MODE", default = "sandbox")]
    pub mode: String,
    /// Sandbox REST app client id.
    #[env("PAYPAL_SANDBOX_CLIENT_ID", default = "")]
    pub sandbox_client_id: String,
    /// Sandbox REST app client secret.
    #[env("PAYPAL_SANDBOX_CLIENT_SECRET", default = "")]
    pub sandbox_client_secret: String,
    /// Sandbox app id (always `APP-80W284485P519543T`).
    #[env("PAYPAL_SANDBOX_APP_ID", default = "APP-80W284485P519543T")]
    pub sandbox_app_id: String,
    /// Live REST app client id.
    #[env("PAYPAL_LIVE_CLIENT_ID", default = "")]
    pub live_client_id: String,
    /// Live REST app client secret.
    #[env("PAYPAL_LIVE_CLIENT_SECRET", default = "")]
    pub live_client_secret: String,
    /// Live app id (`APP-...`).
    #[env("PAYPAL_LIVE_APP_ID", default = "")]
    pub live_app_id: String,
    /// `Sale` (capture) or `Authorization` (authorize); the default order intent.
    #[env("PAYPAL_PAYMENT_ACTION", default = "Sale")]
    pub payment_action: String,
    /// Default currency.
    #[env("PAYPAL_CURRENCY", default = "USD")]
    pub currency: String,
    /// Default notification URL.
    #[env("PAYPAL_NOTIFY_URL")]
    pub notify_url: Option<String>,
    /// Sent as `Accept-Language`.
    #[env("PAYPAL_LOCALE", default = "en_US")]
    pub locale: String,
    /// Validate TLS certificates.
    #[env("PAYPAL_VALIDATE_SSL", default = true)]
    pub validate_ssl: bool,
    /// Total request timeout.
    #[env("PAYPAL_TIMEOUT", seconds, default = 30)]
    pub timeout: ExactDuration,
    /// Connect timeout.
    #[env("PAYPAL_CONNECT_TIMEOUT", seconds, default = 10)]
    pub connect_timeout: ExactDuration,
    /// Retries on 5xx, 429 and connection errors (0 disables them).
    #[env("PAYPAL_MAX_RETRIES", default = 2)]
    pub max_retries: u32,
    /// The webhook id used to verify incoming webhooks.
    #[env("PAYPAL_WEBHOOK_ID")]
    pub webhook_id: Option<String>,
    /// How the webhook handler verifies signatures: `api` (verify-webhook-signature) or `local`.
    #[env("PAYPAL_WEBHOOK_VERIFICATION", default = "api")]
    pub webhook_verification: String,
    /// API base URL override, for proxies and tests.
    #[env("PAYPAL_API_URL")]
    pub api_url: Option<String>,
}

impl fmt::Debug for PayPalSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PayPalSection")
            .field("mode", &self.mode)
            .field("sandbox_client_id", &self.sandbox_client_id)
            .field("sandbox_client_secret", &redact(&self.sandbox_client_secret))
            .field("live_client_id", &self.live_client_id)
            .field("live_client_secret", &redact(&self.live_client_secret))
            .field("currency", &self.currency)
            .field("locale", &self.locale)
            .field("max_retries", &self.max_retries)
            .field("webhook_id", &self.webhook_id)
            .field("webhook_verification", &self.webhook_verification)
            .field("api_url", &self.api_url)
            .finish_non_exhaustive()
    }
}

fn non_empty(value: Option<&String>) -> Option<String> {
    value.filter(|value| !value.is_empty()).cloned()
}

impl PayPalSection {
    /// The framework-independent client settings for this section.
    #[must_use]
    pub fn paypal_config(&self) -> PayPalConfig {
        let sandbox_app_id = if self.sandbox_app_id.is_empty() {
            SANDBOX_APP_ID
        } else {
            &self.sandbox_app_id
        };

        PayPalConfig {
            mode: Mode::parse(&self.mode),
            sandbox: Credentials::new(&self.sandbox_client_id, &self.sandbox_client_secret).app_id(sandbox_app_id),
            live: Credentials::new(&self.live_client_id, &self.live_client_secret).app_id(&self.live_app_id),
            currency: self.currency.clone(),
            locale: if self.locale.is_empty() {
                "en_US".to_owned()
            } else {
                self.locale.clone()
            },
            validate_ssl: self.validate_ssl,
            timeout: self.timeout.into(),
            connect_timeout: self.connect_timeout.into(),
            max_retries: self.max_retries,
            payment_action: normalize_payment_action(&self.payment_action),
            notify_url: non_empty(self.notify_url.as_ref()),
            webhook_id: non_empty(self.webhook_id.as_ref()),
            api_url: non_empty(self.api_url.as_ref()),
        }
    }

    /// Whether the webhook handler verifies signatures locally.
    #[must_use]
    pub fn verifies_locally(&self) -> bool {
        self.webhook_verification.trim().eq_ignore_ascii_case("local")
    }
}
