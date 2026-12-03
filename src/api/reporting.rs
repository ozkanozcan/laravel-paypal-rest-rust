//! Transaction search and balances (`Reporting`).
//!
//! <https://developer.paypal.com/docs/api/transaction-search/v1/>

use jiff::{Timestamp, ToSpan};
use serde_json::Value;

use crate::api::zulu;
use crate::client::{ApiRequest, PayPalClient};
use crate::error::Result;

impl PayPalClient {
    /// Search transactions (`listTransactions()`): `GET /v1/reporting/transactions`.
    ///
    /// `filters` such as `start_date`, `end_date` (at most 31 days apart), `transaction_id`;
    /// `fields` is `all` or a comma-separated list. Paged by the handle.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_transactions(&self, filters: &[(&str, String)], fields: &str) -> Result<Value> {
        let request = filters
            .iter()
            .fold(ApiRequest::get("v1/reporting/transactions"), |request, (key, value)| {
                request.query(key, value)
            })
            .query("fields", if fields.is_empty() { "all" } else { fields })
            .query("page", self.page())
            .query("page_size", self.page_size());

        self.json(request).await
    }

    /// Find one transaction in the last `days_back` days (1 to 31) (`getTransactionDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn get_transaction_details(&self, transaction_id: &str, days_back: i64) -> Result<Option<Value>> {
        let days_back = days_back.clamp(1, 31);
        let now = Timestamp::now();
        let start = now.checked_sub((days_back * 24).hours()).unwrap_or(now);

        let response = self
            .list_transactions(
                &[
                    ("transaction_id", transaction_id.to_owned()),
                    ("start_date", zulu(start)),
                    ("end_date", zulu(now)),
                ],
                "all",
            )
            .await?;

        Ok(response
            .get("transaction_details")
            .and_then(Value::as_array)
            .and_then(|details| details.first())
            .cloned())
    }

    /// Transactions between two instants (`listTransactionsForDateRange()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_transactions_for_date_range(
        &self,
        start: Timestamp,
        end: Timestamp,
        fields: &str,
    ) -> Result<Value> {
        self.list_transactions(&[("start_date", zulu(start)), ("end_date", zulu(end))], fields)
            .await
    }

    /// Transactions of one event code, such as `T0006` (`listTransactionsByType()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_transactions_by_type(
        &self,
        transaction_type: &str,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Value> {
        self.list_transactions(
            &[
                ("transaction_type", transaction_type.to_owned()),
                ("start_date", zulu(start)),
                ("end_date", zulu(end)),
            ],
            "all",
        )
        .await
    }

    /// Transactions with one status: `D`, `P`, `S` or `V` (`listTransactionsByStatus()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_transactions_by_status(&self, status: &str, start: Timestamp, end: Timestamp) -> Result<Value> {
        self.list_transactions(
            &[
                ("transaction_status", status.to_owned()),
                ("start_date", zulu(start)),
                ("end_date", zulu(end)),
            ],
            "all",
        )
        .await
    }

    /// Account balances (`listBalances()`): `GET /v1/reporting/balances`.
    ///
    /// `as_of` defaults to now, `currency` to the handle's currency.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_balances(&self, as_of: Option<Timestamp>, currency: Option<&str>) -> Result<Value> {
        let request = ApiRequest::get("v1/reporting/balances")
            .query(
                "currency_code",
                currency.filter(|c| !c.is_empty()).unwrap_or(self.currency()),
            )
            .query("as_of_time", zulu(as_of.unwrap_or_else(Timestamp::now)));

        self.json(request).await
    }
}
