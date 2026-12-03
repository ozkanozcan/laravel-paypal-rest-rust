//! Invoicing v2: invoices, templates and search (`Invoices`, `InvoicesTemplates`,
//! `InvoicesSearch`).
//!
//! <https://developer.paypal.com/docs/api/invoicing/v2/>

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::amount::IntoDecimal;
use crate::builders::InvoiceSearchFilters;
use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::{Error, Result};

/// The notification options of send, remind and cancel calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceMessage {
    /// Email subject; left out when empty.
    pub subject: String,
    /// Email note; left out when empty.
    pub note: String,
    /// Email the recipient (default `true`).
    pub send_to_recipient: bool,
    /// Email a copy to the merchant (default `false`).
    pub send_to_invoicer: bool,
    /// Extra email addresses.
    pub additional_recipients: Vec<String>,
}

impl Default for InvoiceMessage {
    fn default() -> Self {
        Self {
            subject: String::new(),
            note: String::new(),
            send_to_recipient: true,
            send_to_invoicer: false,
            additional_recipients: Vec::new(),
        }
    }
}

impl InvoiceMessage {
    /// A message with a subject and note.
    #[must_use]
    pub fn new(subject: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            note: note.into(),
            ..Self::default()
        }
    }

    /// The request body (`getInvoiceMessagePayload()`).
    #[must_use]
    pub fn payload(&self) -> Value {
        let mut data = Map::new();
        data.insert("send_to_invoicer".to_owned(), json!(self.send_to_invoicer));
        data.insert("send_to_recipient".to_owned(), json!(self.send_to_recipient));
        if !self.subject.is_empty() {
            data.insert("subject".to_owned(), json!(self.subject));
        }
        if !self.note.is_empty() {
            data.insert("note".to_owned(), json!(self.note));
        }
        if !self.additional_recipients.is_empty() {
            data.insert("additional_recipients".to_owned(), json!(self.additional_recipients));
        }

        Value::Object(data)
    }
}

/// Extract the base64 PNG from the multipart body of `generate-qr-code`.
fn extract_qr_code(body: &str) -> String {
    let lower = body.to_ascii_lowercase();

    if let Some(index) = lower.find("application/octet-stream") {
        let rest = &body[index + "application/octet-stream".len()..];
        let end = rest.find("--").unwrap_or(rest.len());
        let image: String = rest[..end].chars().filter(|c| !c.is_whitespace()).collect();

        if !image.is_empty() {
            return image;
        }
    }

    body.trim().to_owned()
}

impl PayPalClient {
    /// Create a draft invoice (`createInvoice()`): `POST /v2/invoicing/invoices`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_invoice(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v2/invoicing/invoices").json(body)?).await
    }

    /// List invoices (`listInvoices()`), paged by the handle; `fields` such as `["amount"]`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_invoices(&self, fields: &[&str]) -> Result<Value> {
        let request = self
            .paged(ApiRequest::get("v2/invoicing/invoices"), None)
            .query_opt("fields", (!fields.is_empty()).then(|| fields.join(",")));

        self.json(request).await
    }

    /// Send an invoice (`sendInvoice()`): `POST /v2/invoicing/invoices/{id}/send`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn send_invoice(&self, invoice_id: &str, message: &InvoiceMessage) -> Result<Value> {
        self.json(ApiRequest::post(format!("v2/invoicing/invoices/{}/send", seg(invoice_id))).json(&message.payload())?)
            .await
    }

    /// Send a reminder (`sendInvoiceReminder()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn send_invoice_reminder(&self, invoice_id: &str, message: &InvoiceMessage) -> Result<()> {
        self.unit(
            ApiRequest::post(format!("v2/invoicing/invoices/{}/remind", seg(invoice_id))).json(&message.payload())?,
        )
        .await
    }

    /// Cancel a sent invoice (`cancelInvoice()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn cancel_invoice(&self, invoice_id: &str, message: &InvoiceMessage) -> Result<()> {
        self.unit(
            ApiRequest::post(format!("v2/invoicing/invoices/{}/cancel", seg(invoice_id))).json(&message.payload())?,
        )
        .await
    }

    /// Record an external payment (`registerPaymentInvoice()`):
    /// `POST /v2/invoicing/invoices/{id}/payments`.
    ///
    /// `payment_date` is `YYYY-MM-DD`, `method` is `BANK_TRANSFER`, `CASH`, `CHECK` ... The
    /// amount uses the handle's currency.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn register_payment_invoice(
        &self,
        invoice_id: &str,
        payment_date: &str,
        method: &str,
        amount: impl IntoDecimal,
        note: &str,
        payment_id: &str,
    ) -> Result<Value> {
        let body = json!({
            "payment_id": payment_id,
            "payment_date": payment_date,
            "method": method,
            "note": note,
            "amount": self.money(amount)?,
        });

        self.json(ApiRequest::post(format!("v2/invoicing/invoices/{}/payments", seg(invoice_id))).json(&body)?)
            .await
    }

    /// Delete an external payment (`deleteExternalPaymentInvoice()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_external_payment_invoice(&self, invoice_id: &str, transaction_id: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!(
            "v2/invoicing/invoices/{}/payments/{}",
            seg(invoice_id),
            seg(transaction_id)
        )))
        .await
    }

    /// Record an external refund (`refundInvoice()`): `POST /v2/invoicing/invoices/{id}/refunds`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn refund_invoice(
        &self,
        invoice_id: &str,
        refund_date: &str,
        method: &str,
        amount: impl IntoDecimal,
    ) -> Result<Value> {
        let body = json!({
            "refund_date": refund_date,
            "method": method,
            "amount": self.money(amount)?,
        });

        self.json(ApiRequest::post(format!("v2/invoicing/invoices/{}/refunds", seg(invoice_id))).json(&body)?)
            .await
    }

    /// Delete an external refund (`deleteRefundInvoice()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_refund_invoice(&self, invoice_id: &str, transaction_id: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!(
            "v2/invoicing/invoices/{}/refunds/{}",
            seg(invoice_id),
            seg(transaction_id)
        )))
        .await
    }

    /// Generate a QR code (`generateQRCodeInvoice()`); returns the base64 PNG.
    ///
    /// `width` and `height` are 150 to 500 pixels, `action` is `pay` or `details`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidArgument`] for sizes or actions out of range,
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn generate_qr_code_invoice(
        &self,
        invoice_id: &str,
        width: u32,
        height: u32,
        action: &str,
    ) -> Result<String> {
        for (name, value) in [("width", width), ("height", height)] {
            if !(150..=500).contains(&value) {
                return Err(Error::invalid(format!(
                    "QR code {name} must be between 150 and 500 pixels, {value} given."
                )));
            }
        }

        let action = action.to_ascii_lowercase();
        if action != "pay" && action != "details" {
            return Err(Error::invalid(format!(
                "QR code action must be 'pay' or 'details', '{action}' given."
            )));
        }

        let request = ApiRequest::post(format!("v2/invoicing/invoices/{}/generate-qr-code", seg(invoice_id)))
            .json(&json!({ "width": width, "height": height, "action": action }))?;
        let response = self.execute(request).await?;

        Ok(extract_qr_code(&String::from_utf8_lossy(&response.body)))
    }

    /// Reserve the next invoice number (`generateInvoiceNumber()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn generate_invoice_number(&self) -> Result<Value> {
        self.json(ApiRequest::post("v2/invoicing/generate-next-invoice-number").empty_object())
            .await
    }

    /// Show an invoice (`showInvoiceDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown invoice.
    pub async fn show_invoice_details(&self, invoice_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v2/invoicing/invoices/{}", seg(invoice_id))))
            .await
    }

    /// Replace an invoice (`updateInvoice()`): `PUT /v2/invoicing/invoices/{id}`.
    ///
    /// The notification flags are only sent when `false` (PayPal defaults them to `true`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_invoice(
        &self,
        invoice_id: &str,
        body: &impl Serialize,
        send_to_recipient: bool,
        send_to_invoicer: bool,
    ) -> Result<Value> {
        let request = ApiRequest::put(format!("v2/invoicing/invoices/{}", seg(invoice_id)))
            .query_opt("send_to_recipient", (!send_to_recipient).then_some("false"))
            .query_opt("send_to_invoicer", (!send_to_invoicer).then_some("false"))
            .json(body)?;

        self.json(request).await
    }

    /// Delete a draft invoice (`deleteInvoice()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_invoice(&self, invoice_id: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!("v2/invoicing/invoices/{}", seg(invoice_id))))
            .await
    }

    /// Search invoices (`searchInvoices()`): `POST /v2/invoicing/search-invoices`, paged by the
    /// handle.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn search_invoices(&self, filters: &InvoiceSearchFilters) -> Result<Value> {
        let request = self
            .paged(ApiRequest::post("v2/invoicing/search-invoices"), None)
            .json(&filters.payload()?)?;

        self.json(request).await
    }

    // ---------------------------------------------------------------------------------------
    // Templates
    // ---------------------------------------------------------------------------------------

    /// List templates (`listInvoiceTemplates()`); `fields` is `all` or `none`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_invoice_templates(&self, fields: &str) -> Result<Value> {
        let request = ApiRequest::get("v2/invoicing/templates")
            .query("page", self.page())
            .query("page_size", self.page_size())
            .query("fields", if fields.is_empty() { "all" } else { fields });

        self.json(request).await
    }

    /// Create a template (`createInvoiceTemplate()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_invoice_template(&self, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::post("v2/invoicing/templates").json(body)?).await
    }

    /// Show a template (`showInvoiceTemplateDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown template.
    pub async fn show_invoice_template_details(&self, template_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v2/invoicing/templates/{}", seg(template_id))))
            .await
    }

    /// Replace a template (`updateInvoiceTemplate()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_invoice_template(&self, template_id: &str, body: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::put(format!("v2/invoicing/templates/{}", seg(template_id))).json(body)?)
            .await
    }

    /// Delete a template (`deleteInvoiceTemplate()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_invoice_template(&self, template_id: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!(
            "v2/invoicing/templates/{}",
            seg(template_id)
        )))
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_code_is_extracted_from_the_multipart_body() {
        let body = "--b\r\nContent-Type: application/octet-stream\r\n\r\niVBORw0K\r\nGgo=\r\n--b--";

        assert_eq!(extract_qr_code(body), "iVBORw0KGgo=");
        assert_eq!(extract_qr_code("plain"), "plain");
    }

    #[test]
    fn message_payload_leaves_out_empty_fields() {
        let payload = InvoiceMessage::default().payload();

        assert_eq!(payload, json!({ "send_to_invoicer": false, "send_to_recipient": true }));
    }
}
