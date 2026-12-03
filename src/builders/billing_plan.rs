//! The fluent billing plan builder (`BillingPlanBuilder`).

use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::amount::{Amount, IntoDecimal};
use crate::client::PayPalClient;
use crate::error::{Error, Result};

const VALID_INTERVALS: [&str; 4] = ["DAY", "WEEK", "MONTH", "YEAR"];

pub(crate) fn validate_interval(interval: &str) -> Result<String> {
    let upper = interval.to_ascii_uppercase();

    if VALID_INTERVALS.contains(&upper.as_str()) {
        Ok(upper)
    } else {
        Err(Error::invalid(format!(
            "Interval unit must be one of: {}",
            VALID_INTERVALS.join(", ")
        )))
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Cycle {
    trial: bool,
    interval_unit: String,
    interval_count: u32,
    price: Decimal,
    total_cycles: u32,
}

/// Build a billing plan body step by step, then [`build`](Self::build) or
/// [`create`](Self::create) it.
///
/// Trial cycles always come before regular cycles, because PayPal runs cycles in sequence order.
///
/// ```
/// use laravel_paypal_rest::BillingPlanBuilder;
///
/// let plan = BillingPlanBuilder::make()
///     .for_product("PROD-123")
///     .named("Pro", "Pro monthly plan")
///     .with_currency("EUR")
///     .trial_monthly("0", 1)
///     .monthly("9.99", 0)
///     .with_setup_fee("5", "CANCEL")
///     .build()
///     .unwrap();
///
/// assert_eq!(plan["billing_cycles"][0]["tenure_type"], "TRIAL");
/// assert_eq!(plan["billing_cycles"][1]["pricing_scheme"]["fixed_price"]["value"], "9.99");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct BillingPlanBuilder {
    product_id: String,
    name: String,
    description: String,
    currency: String,
    cycles: Vec<Cycle>,
    setup_fee: Option<Decimal>,
    failure_action: String,
    failure_threshold: u32,
    taxes: Option<Value>,
    error: Option<String>,
}

impl Default for BillingPlanBuilder {
    fn default() -> Self {
        Self {
            product_id: String::new(),
            name: String::new(),
            description: String::new(),
            currency: "USD".to_owned(),
            cycles: Vec::new(),
            setup_fee: None,
            failure_action: "CONTINUE".to_owned(),
            failure_threshold: 3,
            taxes: None,
            error: None,
        }
    }
}

impl BillingPlanBuilder {
    /// A new builder (`BillingPlanBuilder::make()`).
    #[must_use]
    pub fn make() -> Self {
        Self::default()
    }

    fn fail(mut self, message: String) -> Self {
        self.error.get_or_insert(message);
        self
    }

    fn decimal(self, price: impl IntoDecimal) -> (Self, Decimal) {
        match price.into_decimal() {
            Ok(value) => (self, value),
            Err(error) => (self.fail(error.to_string()), Decimal::ZERO),
        }
    }

    /// The catalog product id.
    #[must_use]
    pub fn for_product(mut self, product_id: impl Into<String>) -> Self {
        self.product_id = product_id.into();
        self
    }

    /// The plan name and description (an empty description is left out).
    #[must_use]
    pub fn named(mut self, name: impl Into<String>, description: impl Into<String>) -> Self {
        self.name = name.into();
        self.description = description.into();
        self
    }

    /// The currency of all prices (default `USD`).
    #[must_use]
    pub fn with_currency(mut self, currency: &str) -> Self {
        self.currency = currency.to_ascii_uppercase();
        self
    }

    /// Failed payments before the subscription is suspended (default 3).
    #[must_use]
    pub fn with_failure_threshold(mut self, threshold: u32) -> Self {
        self.failure_threshold = threshold;
        self
    }

    /// A setup fee; `failure_action` is `CONTINUE` or `CANCEL` (`CANCEL_SUBSCRIPTION` is
    /// accepted as `CANCEL`).
    #[must_use]
    pub fn with_setup_fee(self, amount: impl IntoDecimal, failure_action: &str) -> Self {
        let action = if failure_action == "CANCEL_SUBSCRIPTION" {
            "CANCEL"
        } else {
            failure_action
        };

        if action != "CONTINUE" && action != "CANCEL" {
            return self.fail("Failure action must be one of: CONTINUE, CANCEL".to_owned());
        }

        let (mut builder, amount) = self.decimal(amount);
        builder.setup_fee = Some(amount);
        builder.failure_action = action.to_owned();
        builder
    }

    /// A tax rate in percent, such as `"8.875"`.
    #[must_use]
    pub fn with_tax(self, percentage: impl IntoDecimal, inclusive: bool) -> Self {
        let (mut builder, percentage) = self.decimal(percentage);
        builder.taxes = Some(json!({ "percentage": Amount::percentage(percentage), "inclusive": inclusive }));
        builder
    }

    fn cycle(self, trial: bool, interval: &str, count: u32, price: impl IntoDecimal, total_cycles: u32) -> Self {
        let interval_unit = match validate_interval(interval) {
            Ok(unit) => unit,
            Err(error) => return self.fail(error.to_string()),
        };
        let (mut builder, price) = self.decimal(price);

        builder.cycles.push(Cycle {
            trial,
            interval_unit,
            interval_count: count,
            price,
            total_cycles,
        });
        builder
    }

    /// A trial cycle (`trialCycle()`).
    #[must_use]
    pub fn trial_cycle(self, interval: &str, count: u32, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.cycle(true, interval, count, price, total_cycles)
    }

    /// A regular cycle (`regularCycle()`); `total_cycles` 0 bills until cancelled.
    #[must_use]
    pub fn regular_cycle(self, interval: &str, count: u32, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.cycle(false, interval, count, price, total_cycles)
    }

    /// Bill every day.
    #[must_use]
    pub fn daily(self, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.regular_cycle("DAY", 1, price, total_cycles)
    }

    /// Bill every week.
    #[must_use]
    pub fn weekly(self, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.regular_cycle("WEEK", 1, price, total_cycles)
    }

    /// Bill every month.
    #[must_use]
    pub fn monthly(self, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.regular_cycle("MONTH", 1, price, total_cycles)
    }

    /// Bill every year.
    #[must_use]
    pub fn annual(self, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.regular_cycle("YEAR", 1, price, total_cycles)
    }

    /// A daily trial.
    #[must_use]
    pub fn trial_daily(self, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.trial_cycle("DAY", 1, price, total_cycles)
    }

    /// A weekly trial.
    #[must_use]
    pub fn trial_weekly(self, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.trial_cycle("WEEK", 1, price, total_cycles)
    }

    /// A monthly trial.
    #[must_use]
    pub fn trial_monthly(self, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.trial_cycle("MONTH", 1, price, total_cycles)
    }

    /// A yearly trial.
    #[must_use]
    pub fn trial_annual(self, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.trial_cycle("YEAR", 1, price, total_cycles)
    }

    /// The plan body for `POST /v1/billing/plans`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for the first invalid interval, price or failure action given.
    pub fn build(&self) -> Result<Value> {
        if let Some(error) = &self.error {
            return Err(Error::InvalidArgument(error.clone()));
        }

        let ordered = self
            .cycles
            .iter()
            .filter(|cycle| cycle.trial)
            .chain(self.cycles.iter().filter(|cycle| !cycle.trial));

        let billing_cycles: Vec<Value> = ordered
            .enumerate()
            .map(|(index, cycle)| {
                json!({
                    "frequency": {
                        "interval_unit": cycle.interval_unit,
                        "interval_count": cycle.interval_count,
                    },
                    "tenure_type": if cycle.trial { "TRIAL" } else { "REGULAR" },
                    "sequence": index + 1,
                    "total_cycles": cycle.total_cycles,
                    "pricing_scheme": {
                        "fixed_price": {
                            "value": Amount::format(cycle.price, &self.currency),
                            "currency_code": self.currency,
                        },
                    },
                })
            })
            .collect();

        let mut preferences = json!({
            "auto_bill_outstanding": true,
            "setup_fee_failure_action": self.failure_action,
            "payment_failure_threshold": self.failure_threshold,
        });

        if let Some(fee) = self.setup_fee {
            preferences["setup_fee"] = json!({
                "value": Amount::format(fee, &self.currency),
                "currency_code": self.currency,
            });
        }

        let mut plan = json!({
            "product_id": self.product_id,
            "name": self.name,
            "status": "ACTIVE",
            "billing_cycles": billing_cycles,
            "payment_preferences": preferences,
        });

        if !self.description.is_empty() {
            plan["description"] = json!(self.description);
        }

        if let Some(taxes) = &self.taxes {
            plan["taxes"] = taxes.clone();
        }

        Ok(plan)
    }

    /// Build and create the plan (`create($provider)`).
    ///
    /// # Errors
    ///
    /// See [`build`](Self::build) and [`PayPalClient::create_plan`].
    pub async fn create(&self, client: &PayPalClient) -> Result<Value> {
        client.create_plan(&self.build()?).await
    }
}
