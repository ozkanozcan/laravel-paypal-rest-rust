//! The subscription helpers (`Subscriptions\Helpers`) and plan pricing updates
//! (`BillingPlans\PricingSchemes`).

use jiff::Timestamp;
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};

use crate::amount::{Amount, IntoDecimal};
use crate::api::zulu;
use crate::builders::billing_plan::validate_interval;
use crate::client::PayPalClient;
use crate::error::{Error, Result};
use crate::experience::ExperienceContext;
use crate::types::Subscription;

#[derive(Debug, Clone, PartialEq)]
enum ProductSpec {
    New {
        name: String,
        description: String,
        kind: String,
        category: String,
    },
    Existing(String),
}

#[derive(Debug, Clone, PartialEq)]
struct PlanCycle {
    interval_unit: String,
    interval_count: u32,
    price: Decimal,
    total_cycles: u32,
}

#[derive(Debug, Clone, PartialEq)]
enum PlanSpec {
    New {
        name: String,
        description: String,
        cycle: PlanCycle,
    },
    Existing(String),
}

/// Create a product, a plan and a subscription in one go, like the PHP subscription helpers.
///
/// ```no_run
/// # async fn run(paypal: laravel_paypal_rest::PayPalClient) -> laravel_paypal_rest::Result<()> {
/// use laravel_paypal_rest::{ExperienceContext, SubscriptionBuilder};
///
/// let subscription = SubscriptionBuilder::new()
///     .add_product("Demo Product", "Demo Product", "SERVICE", "SOFTWARE")
///     .add_plan_trial_pricing("DAY", 7, "0", 1)
///     .add_monthly_plan("Demo Plan", "Demo Plan", "30", 0)
///     .add_setup_fee("9.99")
///     .experience_context(ExperienceContext::new().return_and_cancel_url("https://a/ok", "https://a/cancel"))
///     .setup_subscription(&paypal, "John Doe", "john@example.com", None)
///     .await?;
///
/// println!("{}", subscription.approve_link().unwrap_or_default());
/// # Ok(()) }
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SubscriptionBuilder {
    product: Option<ProductSpec>,
    plan: Option<PlanSpec>,
    trial: Option<PlanCycle>,
    failure_threshold: Option<u32>,
    setup_fee: Option<Decimal>,
    shipping_address: Option<Value>,
    taxes: Option<Value>,
    custom_id: Option<String>,
    experience: ExperienceContext,
    error: Option<String>,
}

impl SubscriptionBuilder {
    /// An empty builder.
    #[must_use]
    pub fn new() -> Self {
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

    /// Create a catalog product first (`addProduct()`); `kind` is `PHYSICAL`, `DIGITAL` or
    /// `SERVICE`. Ignored when a product is already set.
    #[must_use]
    pub fn add_product(mut self, name: &str, description: &str, kind: &str, category: &str) -> Self {
        self.product.get_or_insert_with(|| ProductSpec::New {
            name: name.to_owned(),
            description: description.to_owned(),
            kind: kind.to_owned(),
            category: category.to_owned(),
        });
        self
    }

    /// Use an existing product (`addProductById()`).
    #[must_use]
    pub fn add_product_by_id(mut self, product_id: &str) -> Self {
        self.product = Some(ProductSpec::Existing(product_id.to_owned()));
        self
    }

    /// Use an existing plan (`addBillingPlanById()`).
    #[must_use]
    pub fn add_billing_plan_by_id(mut self, plan_id: &str) -> Self {
        self.plan = Some(PlanSpec::Existing(plan_id.to_owned()));
        self
    }

    /// A trial before the regular cycle (`addPlanTrialPricing()`).
    #[must_use]
    pub fn add_plan_trial_pricing(
        self,
        interval: &str,
        count: u32,
        price: impl IntoDecimal,
        total_cycles: u32,
    ) -> Self {
        let interval_unit = match validate_interval(interval) {
            Ok(unit) => unit,
            Err(error) => return self.fail(error.to_string()),
        };
        let (mut builder, price) = self.decimal(price);

        builder.trial = Some(PlanCycle {
            interval_unit,
            interval_count: count,
            price,
            total_cycles,
        });
        builder
    }

    fn plan(
        self,
        name: &str,
        description: &str,
        price: impl IntoDecimal,
        unit: &str,
        count: u32,
        total_cycles: u32,
    ) -> Self {
        if self.plan.is_some() {
            return self;
        }

        let Ok(interval_unit) = validate_interval(unit) else {
            return self.fail("Billing intervals should either be DAY, WEEK, MONTH, YEAR".to_owned());
        };
        let (mut builder, price) = self.decimal(price);

        builder.plan = Some(PlanSpec::New {
            name: name.to_owned(),
            description: description.to_owned(),
            cycle: PlanCycle {
                interval_unit,
                interval_count: count,
                price,
                total_cycles,
            },
        });
        builder
    }

    /// A daily plan (`addDailyPlan()`).
    #[must_use]
    pub fn add_daily_plan(self, name: &str, description: &str, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.plan(name, description, price, "DAY", 1, total_cycles)
    }

    /// A weekly plan (`addWeeklyPlan()`).
    #[must_use]
    pub fn add_weekly_plan(self, name: &str, description: &str, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.plan(name, description, price, "WEEK", 1, total_cycles)
    }

    /// A monthly plan (`addMonthlyPlan()`).
    #[must_use]
    pub fn add_monthly_plan(self, name: &str, description: &str, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.plan(name, description, price, "MONTH", 1, total_cycles)
    }

    /// A yearly plan (`addAnnualPlan()`).
    #[must_use]
    pub fn add_annual_plan(self, name: &str, description: &str, price: impl IntoDecimal, total_cycles: u32) -> Self {
        self.plan(name, description, price, "YEAR", 1, total_cycles)
    }

    /// A plan with any interval (`addCustomPlan()`).
    #[must_use]
    pub fn add_custom_plan(
        self,
        name: &str,
        description: &str,
        price: impl IntoDecimal,
        interval_unit: &str,
        interval_count: u32,
        total_cycles: u32,
    ) -> Self {
        self.plan(name, description, price, interval_unit, interval_count, total_cycles)
    }

    /// Failed payments before suspension (`addPaymentFailureThreshold()`, default 3).
    #[must_use]
    pub fn add_payment_failure_threshold(mut self, threshold: u32) -> Self {
        self.failure_threshold = Some(threshold);
        self
    }

    /// A setup fee charged at signup (`addSetupFee()`).
    #[must_use]
    pub fn add_setup_fee(self, price: impl IntoDecimal) -> Self {
        let (mut builder, price) = self.decimal(price);
        builder.setup_fee = Some(price);
        builder
    }

    /// The subscriber's shipping address (`addShippingAddress()`).
    #[must_use]
    #[allow(clippy::too_many_arguments)] // mirrors the PHP signature
    pub fn add_shipping_address(
        mut self,
        full_name: &str,
        address_line_1: &str,
        address_line_2: &str,
        admin_area_2: &str,
        admin_area_1: &str,
        postal_code: &str,
        country_code: &str,
    ) -> Self {
        self.shipping_address = Some(json!({
            "name": { "full_name": full_name },
            "address": {
                "address_line_1": address_line_1,
                "address_line_2": address_line_2,
                "admin_area_2": admin_area_2,
                "admin_area_1": admin_area_1,
                "postal_code": postal_code,
                "country_code": country_code,
            },
        }));
        self
    }

    /// A tax override (`addTaxes()`).
    #[must_use]
    pub fn add_taxes(self, percentage: impl IntoDecimal, inclusive: bool) -> Self {
        let (mut builder, percentage) = self.decimal(percentage);
        builder.taxes = Some(json!({ "percentage": Amount::percentage(percentage), "inclusive": inclusive }));
        builder
    }

    /// Your custom id (`addCustomId()`).
    #[must_use]
    pub fn add_custom_id(mut self, custom_id: &str) -> Self {
        self.custom_id = Some(custom_id.to_owned());
        self
    }

    /// The approval experience (brand name, return and cancel URLs), sent as `application_context`.
    #[must_use]
    pub fn experience_context(mut self, context: ExperienceContext) -> Self {
        self.experience = context;
        self
    }

    fn threshold(&self) -> u32 {
        self.failure_threshold.unwrap_or(3)
    }

    fn cycle_json(cycle: &PlanCycle, trial: bool, sequence: u32, currency: &str) -> Value {
        json!({
            "frequency": { "interval_unit": cycle.interval_unit, "interval_count": cycle.interval_count },
            "tenure_type": if trial { "TRIAL" } else { "REGULAR" },
            "sequence": sequence,
            "total_cycles": cycle.total_cycles,
            "pricing_scheme": {
                "fixed_price": { "value": Amount::format(cycle.price, currency), "currency_code": currency },
            },
        })
    }

    /// The plan body the builder would create for `product_id`, in `currency`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when no new plan is configured or an argument was invalid.
    pub fn plan_body(&self, product_id: &str, currency: &str) -> Result<Value> {
        if let Some(error) = &self.error {
            return Err(Error::InvalidArgument(error.clone()));
        }

        let Some(PlanSpec::New {
            name,
            description,
            cycle,
        }) = &self.plan
        else {
            return Err(Error::invalid("No new billing plan configured."));
        };

        let mut cycles = Vec::new();
        if let Some(trial) = &self.trial {
            cycles.push(Self::cycle_json(trial, true, 1, currency));
        }
        cycles.push(Self::cycle_json(
            cycle,
            false,
            if self.trial.is_some() { 2 } else { 1 },
            currency,
        ));

        let mut plan = json!({
            "product_id": product_id,
            "name": name,
            "status": "ACTIVE",
            "billing_cycles": cycles,
            "payment_preferences": {
                "auto_bill_outstanding": true,
                "setup_fee_failure_action": "CONTINUE",
                "payment_failure_threshold": self.threshold(),
            },
        });

        if !description.is_empty() {
            plan["description"] = json!(description);
        }

        Ok(plan)
    }

    /// The subscription body for `plan_id`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when an argument was invalid.
    pub fn subscription_body(
        &self,
        plan_id: &str,
        currency: &str,
        customer_name: &str,
        customer_email: &str,
        start: Option<Timestamp>,
    ) -> Result<Value> {
        if let Some(error) = &self.error {
            return Err(Error::InvalidArgument(error.clone()));
        }

        let mut body = json!({
            "plan_id": plan_id,
            "quantity": "1",
            "subscriber": {
                "name": { "given_name": customer_name },
                "email_address": customer_email,
            },
        });

        if let Some(start) = start {
            body["start_time"] = json!(zulu(start));
        }

        let mut plan_override = Map::new();

        if let Some(fee) = self.setup_fee {
            plan_override.insert(
                "payment_preferences".to_owned(),
                json!({
                    "auto_bill_outstanding": true,
                    "setup_fee": { "value": Amount::format(fee, currency), "currency_code": currency },
                    "setup_fee_failure_action": "CONTINUE",
                    "payment_failure_threshold": self.threshold(),
                }),
            );
        }

        if let Some(taxes) = &self.taxes {
            plan_override.insert("taxes".to_owned(), taxes.clone());
        }

        if !plan_override.is_empty() {
            body["plan"] = Value::Object(plan_override);
        }

        if let Some(address) = &self.shipping_address {
            body["subscriber"]["shipping_address"] = address.clone();
        }

        let context = self.experience.for_subscription();
        if !context.is_empty() {
            body["application_context"] = Value::Object(context);
        }

        if let Some(custom_id) = &self.custom_id {
            body["custom_id"] = json!(custom_id);
        }

        Ok(body)
    }

    /// Create what is missing (product, plan) and the subscription (`setupSubscription()`).
    ///
    /// The returned subscription's `extra` also holds `billing_plan_id` and, when known,
    /// `product_id`, like the PHP helper.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] when no plan (or no product for a new plan) is set, and
    /// [`Error::Api`](crate::Error::Api) when a PayPal call fails.
    pub async fn setup_subscription(
        &self,
        client: &PayPalClient,
        customer_name: &str,
        customer_email: &str,
        start: Option<Timestamp>,
    ) -> Result<Subscription> {
        if let Some(error) = &self.error {
            return Err(Error::InvalidArgument(error.clone()));
        }

        let currency = client.currency().to_owned();

        let product_id = match &self.product {
            Some(ProductSpec::Existing(id)) => Some(id.clone()),
            Some(ProductSpec::New {
                name,
                description,
                kind,
                category,
            }) if matches!(self.plan, Some(PlanSpec::New { .. })) => {
                let mut body = json!({ "name": name, "type": kind, "category": category });
                if !description.is_empty() {
                    body["description"] = json!(description);
                }

                let product = client.create_product(&body).await?;
                Some(
                    product
                        .get("id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| Error::Decode("Failed to add product: no id in the response".to_owned()))?
                        .to_owned(),
                )
            }
            _ => None,
        };

        let plan_id = match &self.plan {
            Some(PlanSpec::Existing(id)) => id.clone(),
            Some(PlanSpec::New { .. }) => {
                let product_id = product_id.as_deref().ok_or_else(|| {
                    Error::invalid("No product set. Call add_product() or add_product_by_id() first.")
                })?;
                let plan = client.create_plan(&self.plan_body(product_id, &currency)?).await?;

                plan.get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::Decode("Failed to add billing plan: no id in the response".to_owned()))?
                    .to_owned()
            }
            None => {
                return Err(Error::invalid(
                    "No billing plan set. Call add_billing_plan_by_id() or a plan creation method first.",
                ));
            }
        };

        let body = self.subscription_body(&plan_id, &currency, customer_name, customer_email, start)?;
        let mut subscription = client.create_subscription(&body).await?;

        subscription.extra.insert("billing_plan_id".to_owned(), json!(plan_id));
        if let Some(product_id) = product_id {
            subscription.extra.insert("product_id".to_owned(), json!(product_id));
        }

        Ok(subscription)
    }
}

/// Update a plan's prices (`addPricingScheme()` + `processBillingPlanPricingUpdates()`).
///
/// When a price has no billing cycle sequence, the plan is fetched and trial prices map to the
/// trial cycles in order, regular prices to the regular cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanPricingUpdate {
    plan_id: String,
    currency: Option<String>,
    schemes: Vec<(bool, Option<u32>, Decimal)>,
    error: Option<String>,
}

impl PlanPricingUpdate {
    /// Update the prices of `plan_id`.
    #[must_use]
    pub fn new(plan_id: impl Into<String>) -> Self {
        Self {
            plan_id: plan_id.into(),
            currency: None,
            schemes: Vec::new(),
            error: None,
        }
    }

    /// The currency (default: the client's currency).
    #[must_use]
    pub fn currency(mut self, currency: &str) -> Self {
        self.currency = Some(currency.to_ascii_uppercase());
        self
    }

    /// A new fixed price for a trial or regular cycle; `sequence` 1 to 99 targets a cycle.
    #[must_use]
    pub fn add_pricing_scheme(mut self, price: impl IntoDecimal, trial: bool, sequence: Option<u32>) -> Self {
        if let Some(sequence) = sequence
            && !(1..=99).contains(&sequence)
        {
            self.error.get_or_insert(format!(
                "Billing cycle sequence must be between 1 and 99, {sequence} given."
            ));
            return self;
        }

        match price.into_decimal() {
            Ok(price) => self.schemes.push((trial, sequence, price)),
            Err(error) => {
                self.error.get_or_insert(error.to_string());
            }
        }

        self
    }

    fn resolve(&self, plan: &Value) -> Result<Vec<(u32, Decimal)>> {
        let mut trials = Vec::new();
        let mut regular = None;

        for cycle in plan
            .get("billing_cycles")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
        {
            let Some(sequence) = cycle
                .get("sequence")
                .and_then(Value::as_u64)
                .and_then(|s| u32::try_from(s).ok())
            else {
                continue;
            };

            match cycle.get("tenure_type").and_then(Value::as_str) {
                Some("TRIAL") => trials.push(sequence),
                Some("REGULAR") => regular = Some(sequence),
                _ => {}
            }
        }

        trials.sort_unstable();
        let mut trial_iter = trials.into_iter();

        self.schemes
            .iter()
            .map(|(trial, sequence, price)| {
                let sequence = match sequence {
                    Some(sequence) => Some(*sequence),
                    None if *trial => trial_iter.next(),
                    None => regular,
                };

                sequence.map(|sequence| (sequence, *price)).ok_or_else(|| {
                    Error::invalid(format!(
                        "The plan has no matching {} billing cycle for this price. Pass the billing cycle sequence to add_pricing_scheme().",
                        if *trial { "trial" } else { "regular" }
                    ))
                })
            })
            .collect()
    }

    /// Send the update (`processBillingPlanPricingUpdates()`).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for invalid sequences or prices that match no cycle,
    /// [`Error::Api`](crate::Error::Api) when PayPal refuses it.
    pub async fn process(&self, client: &PayPalClient) -> Result<()> {
        if let Some(error) = &self.error {
            return Err(Error::InvalidArgument(error.clone()));
        }

        let currency = self.currency.clone().unwrap_or_else(|| client.currency().to_owned());

        let resolved = if self.schemes.iter().any(|(_, sequence, _)| sequence.is_none()) {
            let plan = client.show_plan_details(&self.plan_id).await?;
            self.resolve(&plan)?
        } else {
            self.resolve(&Value::Null)?
        };

        let pricing: Vec<Value> = resolved
            .into_iter()
            .map(|(sequence, price)| {
                json!({
                    "billing_cycle_sequence": sequence,
                    "pricing_scheme": {
                        "fixed_price": { "value": Amount::format(price, &currency), "currency_code": currency },
                    },
                })
            })
            .collect();

        client.update_plan_pricing(&self.plan_id, &pricing).await
    }
}
