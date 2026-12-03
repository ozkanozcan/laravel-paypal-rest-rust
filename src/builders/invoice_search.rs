//! Invoice search filters (`InvoiceSearch\Filters`).

use jiff::civil::Date;
use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Map, Value, json};

use crate::amount::{Amount, IntoDecimal};
use crate::api::zulu;
use crate::error::{Error, Result};

/// Invoice statuses PayPal can search for.
pub const INVOICE_STATUSES: [&str; 16] = [
    "DRAFT",
    "SENT",
    "SCHEDULED",
    "PAID",
    "MARKED_AS_PAID",
    "CANCELLED",
    "REFUNDED",
    "PARTIALLY_PAID",
    "PARTIALLY_REFUNDED",
    "MARKED_AS_REFUNDED",
    "UNPAID",
    "PAYMENT_PENDING",
    "AUTO_CANCELLED",
    "PAID_EXTERNAL",
    "REFUNDED_EXTERNAL",
    "SHARED",
];

/// The date fields invoices can be searched by.
pub const INVOICE_DATE_TYPES: [&str; 4] = ["invoice_date", "due_date", "payment_date", "creation_date"];

/// Filters for [`PayPalClient::search_invoices`](crate::PayPalClient::search_invoices).
///
/// ```
/// use laravel_paypal_rest::InvoiceSearchFilters;
///
/// let filters = InvoiceSearchFilters::new()
///     .recipient_email("bill@example.com")
///     .status(&["PAID", "SENT"])
///     .amount_range("10", "100", "USD")
///     .date_range("2026-01-01", "2026-01-31", "invoice_date");
///
/// let payload = filters.payload().unwrap();
/// assert_eq!(payload["invoice_date_range"]["start"], "2026-01-01");
/// assert_eq!(payload["total_amount_range"]["upper_amount"]["value"], "100.00");
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InvoiceSearchFilters {
    filters: Map<String, Value>,
    error: Option<String>,
}

enum Point {
    Date(Date),
    Instant(Timestamp),
}

fn parse_point(value: &str) -> Result<Point> {
    let value = value.trim();

    if let Ok(timestamp) = value.parse::<Timestamp>() {
        return Ok(Point::Instant(timestamp));
    }

    if let Ok(date) = value.parse::<Date>() {
        return Ok(Point::Date(date));
    }

    if let Ok(datetime) = value.parse::<jiff::civil::DateTime>() {
        return datetime
            .to_zoned_datetime(TimeZone::UTC)
            .map(|zoned| Point::Instant(zoned.timestamp()))
            .map_err(|error| Error::invalid(error.to_string()));
    }

    Err(Error::invalid(format!("'{value}' is not a valid date.")))
}

fn as_date(point: &Point) -> Date {
    match point {
        Point::Date(date) => *date,
        Point::Instant(timestamp) => timestamp.to_zoned_datetime(TimeZone::UTC).date(),
    }
}

fn as_instant(point: &Point, end_of_day: bool) -> Result<Timestamp> {
    match point {
        Point::Instant(timestamp) => Ok(*timestamp),
        Point::Date(date) => {
            let time = if end_of_day {
                jiff::civil::time(23, 59, 59, 0)
            } else {
                jiff::civil::time(0, 0, 0, 0)
            };

            date.to_datetime(time)
                .to_zoned_datetime(TimeZone::UTC)
                .map(|zoned| zoned.timestamp())
                .map_err(|error| Error::invalid(error.to_string()))
        }
    }
}

impl InvoiceSearchFilters {
    /// No filters.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn set(mut self, key: &str, value: Value) -> Self {
        self.filters.insert(key.to_owned(), value);
        self
    }

    fn fail(mut self, message: String) -> Self {
        self.error.get_or_insert(message);
        self
    }

    /// `addInvoiceFilterByRecipientEmail()`.
    #[must_use]
    pub fn recipient_email(self, email: &str) -> Self {
        self.set("recipient_email", json!(email))
    }

    /// `addInvoiceFilterByRecipientFirstName()`.
    #[must_use]
    pub fn recipient_first_name(self, name: &str) -> Self {
        self.set("recipient_first_name", json!(name))
    }

    /// `addInvoiceFilterByRecipientLastName()`.
    #[must_use]
    pub fn recipient_last_name(self, name: &str) -> Self {
        self.set("recipient_last_name", json!(name))
    }

    /// `addInvoiceFilterByRecipientBusinessName()`.
    #[must_use]
    pub fn recipient_business_name(self, name: &str) -> Self {
        self.set("recipient_business_name", json!(name))
    }

    /// `addInvoiceFilterByInvoiceNumber()`.
    #[must_use]
    pub fn invoice_number(self, number: &str) -> Self {
        self.set("invoice_number", json!(number))
    }

    /// `addInvoiceFilterByInvoiceStatus()`; every status must be one of [`INVOICE_STATUSES`].
    #[must_use]
    pub fn status(self, statuses: &[&str]) -> Self {
        if statuses.iter().any(|status| !INVOICE_STATUSES.contains(status)) {
            return self.fail(format!(
                "status should be always one of these: {}",
                INVOICE_STATUSES.join(",")
            ));
        }

        self.set("status", json!(statuses))
    }

    /// `addInvoiceFilterByReferenceorMemo()`: the reference, or the memo when `memo` is `true`.
    #[must_use]
    pub fn reference_or_memo(self, text: &str, memo: bool) -> Self {
        self.set(if memo { "memo" } else { "reference" }, json!(text))
    }

    /// `addInvoiceFilterByCurrencyCode()`.
    #[must_use]
    pub fn currency_code(self, currency: &str) -> Self {
        self.set("currency_code", json!(currency.to_ascii_uppercase()))
    }

    /// `addInvoiceFilterByAmountRange()`; `start` must not exceed `end`.
    #[must_use]
    pub fn amount_range(self, start: impl IntoDecimal, end: impl IntoDecimal, currency: &str) -> Self {
        let (start, end) = match (start.into_decimal(), end.into_decimal()) {
            (Ok(start), Ok(end)) => (start, end),
            (Err(error), _) | (_, Err(error)) => return self.fail(error.to_string()),
        };

        if start > end {
            return self.fail("Starting amount should always be less than end amount!".to_owned());
        }

        let currency = currency.to_ascii_uppercase();

        self.set(
            "total_amount_range",
            json!({
                "lower_amount": { "currency_code": currency, "value": Amount::format(start, &currency) },
                "upper_amount": { "currency_code": currency, "value": Amount::format(end, &currency) },
            }),
        )
    }

    /// `addInvoiceFilterByDateRange()`; `date_type` is one of [`INVOICE_DATE_TYPES`].
    ///
    /// `invoice_date` and `due_date` are date ranges (`YYYY-MM-DD`). `payment_date` and
    /// `creation_date` are date-time ranges: a bare date covers the whole UTC day.
    #[must_use]
    pub fn date_range(self, start: &str, end: &str, date_type: &str) -> Self {
        if !INVOICE_DATE_TYPES.contains(&date_type) {
            return self.fail(format!(
                "date type should be always one of these: {}",
                INVOICE_DATE_TYPES.join(",")
            ));
        }

        let (start, end) = match (parse_point(start), parse_point(end)) {
            (Ok(start), Ok(end)) => (start, end),
            (Err(error), _) | (_, Err(error)) => return self.fail(error.to_string()),
        };

        let key = format!("{date_type}_range");

        if matches!(date_type, "payment_date" | "creation_date") {
            let (start, end) = match (as_instant(&start, false), as_instant(&end, true)) {
                (Ok(start), Ok(end)) => (start, end),
                (Err(error), _) | (_, Err(error)) => return self.fail(error.to_string()),
            };

            if start > end {
                return self.fail("Starting date should always be less than the end date!".to_owned());
            }

            return self.set(&key, json!({ "start": zulu(start), "end": zulu(end) }));
        }

        let (start, end) = (as_date(&start), as_date(&end));
        if start > end {
            return self.fail("Starting date should always be less than the end date!".to_owned());
        }

        self.set(&key, json!({ "start": start.to_string(), "end": end.to_string() }))
    }

    /// `addInvoiceFilterByArchivedStatus()`: `None` searches both.
    #[must_use]
    pub fn archived(self, archived: Option<bool>) -> Self {
        self.set("archived", json!(archived))
    }

    /// `addInvoiceFilterByFields()`.
    #[must_use]
    pub fn fields(self, fields: &[&str]) -> Self {
        self.set("fields", json!(fields))
    }

    /// The search body.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for the first invalid filter given.
    pub fn payload(&self) -> Result<Value> {
        match &self.error {
            Some(error) => Err(Error::InvalidArgument(error.clone())),
            None => Ok(Value::Object(self.filters.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datetime_ranges_cover_whole_days() {
        let payload = InvoiceSearchFilters::new()
            .date_range("2026-01-01", "2026-01-02", "payment_date")
            .payload()
            .unwrap();

        assert_eq!(
            payload["payment_date_range"],
            json!({ "start": "2026-01-01T00:00:00Z", "end": "2026-01-02T23:59:59Z" })
        );
    }

    #[test]
    fn invalid_filters_are_reported() {
        assert!(InvoiceSearchFilters::new().status(&["NOPE"]).payload().is_err());
        assert!(
            InvoiceSearchFilters::new()
                .amount_range("10", "1", "USD")
                .payload()
                .is_err()
        );
        assert!(
            InvoiceSearchFilters::new()
                .date_range("2026-02-01", "2026-01-01", "due_date")
                .payload()
                .is_err()
        );
        assert!(
            InvoiceSearchFilters::new()
                .date_range("2026-01-01", "2026-01-02", "ship_date")
                .payload()
                .is_err()
        );
    }
}
