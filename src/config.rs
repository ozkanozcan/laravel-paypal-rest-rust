//! Client settings, the equivalent of `config/paypal.php`.

use std::fmt;
use std::time::Duration;

use crate::error::{Error, Result};

/// The sandbox base URL.
pub const SANDBOX_API_URL: &str = "https://api-m.sandbox.paypal.com";
/// The live base URL.
pub const LIVE_API_URL: &str = "https://api-m.paypal.com";
/// The fixed app id PayPal uses for every sandbox application.
pub const SANDBOX_APP_ID: &str = "APP-80W284485P519543T";

/// Currencies the PayPal REST API accepts, from <https://developer.paypal.com/reference/currency-codes/>.
///
/// Same list as the PHP package: INR is kept for PayPal India domestic accounts, RUB is not
/// supported since PayPal suspended Russian services.
pub const SUPPORTED_CURRENCIES: [&str; 25] = [
    "AUD", "BRL", "CAD", "CHF", "CNY", "CZK", "DKK", "EUR", "GBP", "HKD", "HUF", "ILS", "INR", "JPY", "MXN", "MYR",
    "NOK", "NZD", "PHP", "PLN", "SEK", "SGD", "THB", "TWD", "USD",
];

/// Check that `currency` is a supported PayPal currency code (`setCurrency()`).
///
/// # Errors
///
/// [`Error::Config`] for an unsupported code.
pub fn validate_currency(currency: &str) -> Result<String> {
    let currency = currency.trim().to_ascii_uppercase();

    if SUPPORTED_CURRENCIES.contains(&currency.as_str()) {
        Ok(currency)
    } else {
        Err(Error::Config(format!(
            "'{currency}' is not a supported PayPal currency code. See https://developer.paypal.com/reference/currency-codes/ for the full list."
        )))
    }
}

/// The PayPal environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// `https://api-m.sandbox.paypal.com`.
    #[default]
    Sandbox,
    /// `https://api-m.paypal.com`.
    Live,
}

impl Mode {
    /// Parse a mode like the PHP package: `sandbox` is the sandbox, anything else is live.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("sandbox") {
            Self::Sandbox
        } else {
            Self::Live
        }
    }

    /// `sandbox` or `live`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::Live => "live",
        }
    }

    /// The REST API base URL of this environment.
    #[must_use]
    pub fn api_url(self) -> &'static str {
        match self {
            Self::Sandbox => SANDBOX_API_URL,
            Self::Live => LIVE_API_URL,
        }
    }

    /// The classic IPN postback URL of this environment.
    #[must_use]
    pub fn ipn_url(self) -> &'static str {
        match self {
            Self::Sandbox => "https://ipnpb.sandbox.paypal.com/cgi-bin/webscr",
            Self::Live => "https://ipnpb.paypal.com/cgi-bin/webscr",
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Client id, secret and app id of one environment.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    /// REST app client id.
    pub client_id: String,
    /// REST app client secret. Never logged.
    pub client_secret: String,
    /// The app id (`APP-...`). PayPal also returns it with every access token.
    pub app_id: String,
}

impl Credentials {
    /// Credentials with an empty app id.
    #[must_use]
    pub fn new(client_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            app_id: String::new(),
        }
    }

    /// Set the app id.
    #[must_use]
    pub fn app_id(mut self, app_id: impl Into<String>) -> Self {
        self.app_id = app_id.into();
        self
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("client_id", &self.client_id)
            .field("client_secret", &redact(&self.client_secret))
            .field("app_id", &self.app_id)
            .finish()
    }
}

pub(crate) fn redact(secret: &str) -> &'static str {
    if secret.is_empty() { "<unset>" } else { "<redacted>" }
}

/// Settings of a [`PayPalClient`](crate::PayPalClient), the equivalent of `config/paypal.php`.
#[derive(Clone, PartialEq)]
pub struct PayPalConfig {
    /// `sandbox` or `live` (`PAYPAL_MODE`).
    pub mode: Mode,
    /// Sandbox credentials (`PAYPAL_SANDBOX_*`).
    pub sandbox: Credentials,
    /// Live credentials (`PAYPAL_LIVE_*`).
    pub live: Credentials,
    /// Default currency for helpers that build amounts (`PAYPAL_CURRENCY`).
    pub currency: String,
    /// Sent as `Accept-Language` (`PAYPAL_LOCALE`).
    pub locale: String,
    /// Validate TLS certificates (`PAYPAL_VALIDATE_SSL`). Only turn off against a local proxy.
    pub validate_ssl: bool,
    /// Total request timeout (`PAYPAL_TIMEOUT`).
    pub timeout: Duration,
    /// Connect timeout (`PAYPAL_CONNECT_TIMEOUT`).
    pub connect_timeout: Duration,
    /// Retries on 5xx, 429 and connection errors; `0` disables them (`PAYPAL_MAX_RETRIES`).
    pub max_retries: u32,
    /// The default order intent: `CAPTURE` (PHP `Sale`) or `AUTHORIZE` (`PAYPAL_PAYMENT_ACTION`).
    pub payment_action: String,
    /// Default notification URL for webhooks and IPN (`PAYPAL_NOTIFY_URL`).
    pub notify_url: Option<String>,
    /// The webhook id used to verify incoming webhooks (`PAYPAL_WEBHOOK_ID`).
    pub webhook_id: Option<String>,
    /// Override the API base URL, for proxies and tests. `None` uses the mode's URL.
    pub api_url: Option<String>,
}

impl Default for PayPalConfig {
    fn default() -> Self {
        Self {
            mode: Mode::Sandbox,
            sandbox: Credentials::default().app_id(SANDBOX_APP_ID),
            live: Credentials::default(),
            currency: "USD".to_owned(),
            locale: "en_US".to_owned(),
            validate_ssl: true,
            timeout: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(10),
            max_retries: 2,
            payment_action: "CAPTURE".to_owned(),
            notify_url: None,
            webhook_id: None,
            api_url: None,
        }
    }
}

impl fmt::Debug for PayPalConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PayPalConfig")
            .field("mode", &self.mode)
            .field("sandbox", &self.sandbox)
            .field("live", &self.live)
            .field("currency", &self.currency)
            .field("locale", &self.locale)
            .field("validate_ssl", &self.validate_ssl)
            .field("timeout", &self.timeout)
            .field("connect_timeout", &self.connect_timeout)
            .field("max_retries", &self.max_retries)
            .field("payment_action", &self.payment_action)
            .field("notify_url", &self.notify_url)
            .field("webhook_id", &self.webhook_id)
            .field("api_url", &self.api_url)
            .finish()
    }
}

impl PayPalConfig {
    /// A sandbox configuration with the given credentials.
    #[must_use]
    pub fn sandbox(client_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self {
            mode: Mode::Sandbox,
            sandbox: Credentials::new(client_id, client_secret).app_id(SANDBOX_APP_ID),
            ..Self::default()
        }
    }

    /// A live configuration with the given credentials.
    #[must_use]
    pub fn live(client_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self {
            mode: Mode::Live,
            live: Credentials::new(client_id, client_secret),
            ..Self::default()
        }
    }

    /// The credentials of the active mode.
    #[must_use]
    pub fn credentials(&self) -> &Credentials {
        match self.mode {
            Mode::Sandbox => &self.sandbox,
            Mode::Live => &self.live,
        }
    }

    /// The API base URL: the override, or the mode's URL. Never ends with `/`.
    #[must_use]
    pub fn base_url(&self) -> String {
        self.api_url
            .as_deref()
            .filter(|url| !url.is_empty())
            .unwrap_or(self.mode.api_url())
            .trim_end_matches('/')
            .to_owned()
    }

    /// Set the default currency.
    #[must_use]
    pub fn currency(mut self, currency: impl Into<String>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Set the locale sent as `Accept-Language`.
    #[must_use]
    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        self.locale = locale.into();
        self
    }

    /// Set the retry count.
    #[must_use]
    pub fn max_retries(mut self, retries: u32) -> Self {
        self.max_retries = retries;
        self
    }

    /// Set the total and connect timeouts.
    #[must_use]
    pub fn timeouts(mut self, timeout: Duration, connect_timeout: Duration) -> Self {
        self.timeout = timeout;
        self.connect_timeout = connect_timeout;
        self
    }

    /// Override the API base URL (proxies, tests).
    #[must_use]
    pub fn api_url(mut self, url: impl Into<String>) -> Self {
        self.api_url = Some(url.into());
        self
    }

    /// Set the webhook id used for webhook verification.
    #[must_use]
    pub fn webhook_id(mut self, id: impl Into<String>) -> Self {
        self.webhook_id = Some(id.into());
        self
    }

    /// Set the notification URL.
    #[must_use]
    pub fn notify_url(mut self, url: impl Into<String>) -> Self {
        self.notify_url = Some(url.into());
        self
    }

    /// Set the default payment action. `Sale` (the PHP default) maps to `CAPTURE` and
    /// `Authorization` to `AUTHORIZE`.
    #[must_use]
    pub fn payment_action(mut self, action: impl AsRef<str>) -> Self {
        self.payment_action = normalize_payment_action(action.as_ref());
        self
    }

    /// Check credentials and currency, like the PHP constructor.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the client id or secret of the active mode is empty, or the
    /// currency is not supported.
    pub fn validate(&self) -> Result<()> {
        let credentials = self.credentials();

        for (name, value) in [
            ("client_id", &credentials.client_id),
            ("client_secret", &credentials.client_secret),
        ] {
            if value.is_empty() {
                return Err(Error::Config(format!(
                    "{name} missing from the {} configuration. Please add your application {name}.",
                    self.mode
                )));
            }
        }

        validate_currency(&self.currency).map(|_| ())
    }
}

/// Map the PHP package's `payment_action` values to an Orders v2 intent.
#[must_use]
pub fn normalize_payment_action(action: &str) -> String {
    match action.trim().to_ascii_lowercase().as_str() {
        "authorization" | "authorize" | "order" => "AUTHORIZE".to_owned(),
        _ => "CAPTURE".to_owned(),
    }
}
