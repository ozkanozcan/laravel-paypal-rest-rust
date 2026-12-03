//! Money as PayPal expects it: decimal strings, never floats.

use std::fmt;
use std::str::FromStr;

use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Currencies PayPal rejects decimal amounts for.
pub const ZERO_DECIMAL_CURRENCIES: [&str; 3] = ["HUF", "JPY", "TWD"];

/// Amount formatting helpers, the counterpart of the PHP `Amount` service.
///
/// Values are [`Decimal`]s, so `0.1 + 0.2` is exactly `0.30`. Rounding is half away from zero,
/// like PHP's `number_format`.
#[derive(Debug, Clone, Copy)]
pub struct Amount;

impl Amount {
    /// Number of decimals PayPal accepts for `currency`: 0 for HUF, JPY and TWD, else 2.
    #[must_use]
    pub fn decimals(currency: &str) -> u32 {
        if ZERO_DECIMAL_CURRENCIES.contains(&currency.to_ascii_uppercase().as_str()) {
            0
        } else {
            2
        }
    }

    /// Format an amount as the decimal string PayPal expects for `currency`.
    ///
    /// ```
    /// use laravel_paypal_rest::Amount;
    /// use rust_decimal::Decimal;
    ///
    /// assert_eq!(Amount::format(Decimal::new(1005, 1), "USD"), "100.50");
    /// assert_eq!(Amount::format(Decimal::new(1005, 1), "JPY"), "101");
    /// ```
    #[must_use]
    pub fn format(amount: Decimal, currency: &str) -> String {
        let decimals = Self::decimals(currency);
        let mut rounded = amount.round_dp_with_strategy(decimals, RoundingStrategy::MidpointAwayFromZero);
        rounded.rescale(decimals);

        rounded.to_string()
    }

    /// Parse a decimal string (`"10"`, `"10.5"`, `"10.50"`) and format it for `currency`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when `value` is not a decimal number.
    pub fn parse(value: &str, currency: &str) -> Result<String> {
        let decimal = Decimal::from_str(value.trim())
            .map_err(|_| Error::invalid(format!("'{value}' is not a valid decimal amount.")))?;

        Ok(Self::format(decimal, currency))
    }

    /// Format a percentage (a tax rate) with at least two and up to six decimals, without
    /// rounding typical rates such as `8.875`.
    ///
    /// ```
    /// use laravel_paypal_rest::Amount;
    /// use rust_decimal::Decimal;
    ///
    /// assert_eq!(Amount::percentage(Decimal::new(8875, 3)), "8.875");
    /// assert_eq!(Amount::percentage(Decimal::from(19)), "19.00");
    /// ```
    #[must_use]
    pub fn percentage(percentage: Decimal) -> String {
        let mut value = percentage.round_dp_with_strategy(6, RoundingStrategy::MidpointAwayFromZero);
        value = value.normalize();

        if value.scale() < 2 {
            value.rescale(2);
        }

        value.to_string()
    }
}

/// A PayPal `money` object: `{"currency_code": "USD", "value": "10.00"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Money {
    /// ISO 4217 currency code.
    pub currency_code: String,
    /// Decimal string, formatted for the currency.
    pub value: String,
}

impl Money {
    /// Money from a [`Decimal`], formatted with the currency's precision.
    #[must_use]
    pub fn new(amount: Decimal, currency: &str) -> Self {
        let currency_code = currency.to_ascii_uppercase();

        Self {
            value: Amount::format(amount, &currency_code),
            currency_code,
        }
    }

    /// Money from a decimal string such as `"19.99"`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when `value` is not a decimal number.
    pub fn parse(value: &str, currency: &str) -> Result<Self> {
        let currency_code = currency.to_ascii_uppercase();

        Ok(Self {
            value: Amount::parse(value, &currency_code)?,
            currency_code,
        })
    }

    /// Money from minor units (cents): `Money::from_minor(1999, "USD")` is `19.99`.
    #[must_use]
    pub fn from_minor(minor: i64, currency: &str) -> Self {
        Self::new(Decimal::new(minor, Amount::decimals(currency)), currency)
    }

    /// The value as a [`Decimal`].
    ///
    /// # Errors
    ///
    /// [`Error::Decode`] when PayPal sent a value that is not a decimal.
    pub fn decimal(&self) -> Result<Decimal> {
        Decimal::from_str(&self.value).map_err(|_| Error::Decode(format!("'{}' is not a decimal", self.value)))
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.value, self.currency_code)
    }
}

/// Anything that can be turned into a PayPal decimal amount: [`Decimal`], integers, or a
/// decimal string.
pub trait IntoDecimal {
    /// Convert into a [`Decimal`].
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for strings that are not decimal numbers.
    fn into_decimal(self) -> Result<Decimal>;
}

impl IntoDecimal for Decimal {
    fn into_decimal(self) -> Result<Decimal> {
        Ok(self)
    }
}

impl IntoDecimal for &str {
    fn into_decimal(self) -> Result<Decimal> {
        Decimal::from_str(self.trim()).map_err(|_| Error::invalid(format!("'{self}' is not a valid decimal amount.")))
    }
}

impl IntoDecimal for String {
    fn into_decimal(self) -> Result<Decimal> {
        self.as_str().into_decimal()
    }
}

macro_rules! int_into_decimal {
    ($($ty:ty),*) => {$(
        impl IntoDecimal for $ty {
            fn into_decimal(self) -> Result<Decimal> {
                Ok(Decimal::from(self))
            }
        }
    )*};
}

int_into_decimal!(i32, i64, u32, u64);
