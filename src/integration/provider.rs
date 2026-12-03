use ::laravel::config::{Config, Env};
use ::laravel::container::Registrar;
use ::laravel::foundation::ServiceProvider;

use crate::client::PayPalClient;
use crate::integration::config::PayPalSection;

/// Registers the `paypal` config section and the [`PayPalClient`] singleton
/// (`PayPalServiceProvider`).
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(laravel_paypal_rest::PayPalServiceProvider);
/// })
/// ```
///
/// Resolve the client anywhere with [`paypal()`](crate::paypal), `Inject<PayPalClient>`, or
/// `laravel::resolve::<PayPalClient>().await?`. The singleton shares one connection pool and one
/// cached access token across the application.
#[derive(Debug, Clone, Copy, Default)]
pub struct PayPalServiceProvider;

impl ServiceProvider for PayPalServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app| {
            let settings = app.config().section::<PayPalSection>();

            Ok(PayPalClient::new(settings.paypal_config())?)
        });

        app.discover(env!("CARGO_CRATE_NAME"));
    }
}

/// The application's [`PayPalClient`], the equivalent of the PHP `PayPal` facade
/// (`PayPal::setProvider()` / `PayPal::getProvider()`).
///
/// # Errors
///
/// Fails when the provider is not registered or the configuration is invalid (no client id or
/// secret for the active mode, unsupported currency).
pub async fn paypal() -> ::laravel::Result<PayPalClient> {
    let client = ::laravel::resolve::<PayPalClient>().await?;

    Ok((*client).clone())
}
