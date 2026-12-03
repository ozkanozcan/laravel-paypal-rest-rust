//! Customer disputes and dispute actions (`Disputes`, `DisputesActions`, `VerifyDocuments`).
//!
//! <https://developer.paypal.com/docs/api/customer-disputes/v1/>

use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::amount::{IntoDecimal, Money};
use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::{Error, Result};
use crate::transport::{Body, MultipartPart};

/// Largest evidence file PayPal accepts.
pub const MAX_EVIDENCE_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// Largest total evidence per request.
pub const MAX_EVIDENCE_TOTAL_BYTES: u64 = 50 * 1024 * 1024;

const INVALID_EVIDENCE: &str = "Invalid evidence file type provided. 1. The party can upload up to 50 MB of files per request. 2. Individual files must be smaller than 10 MB. 3. The supported file formats are JPG, JPEG, GIF, PNG, and PDF.";

/// The evidence MIME type for a file name, `None` for unsupported types (`VerifyDocuments::getMimeType`).
#[must_use]
pub fn evidence_mime_type(file_name: &str) -> Option<&'static str> {
    let extension = Path::new(file_name).extension()?.to_str()?.to_ascii_lowercase();

    match extension.as_str() {
        "pdf" => Some("application/pdf"),
        "gif" => Some("image/gif"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        _ => None,
    }
}

/// Read and check evidence files (`VerifyDocuments::isValidEvidenceFile`): JPG, JPEG, GIF, PNG
/// or PDF, each at most 10 MB, 50 MB in total.
async fn evidence_parts(files: &[&Path]) -> Result<Vec<MultipartPart>> {
    let mut parts = Vec::with_capacity(files.len());
    let mut total = 0u64;

    for file in files {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| Error::invalid(INVALID_EVIDENCE))?
            .to_owned();
        let mime = evidence_mime_type(&name).ok_or_else(|| Error::invalid(INVALID_EVIDENCE))?;
        let size = tokio::fs::metadata(file)
            .await
            .map_err(|error| Error::invalid(format!("Cannot read evidence file {name}: {error}")))?
            .len();

        total += size;
        if size > MAX_EVIDENCE_FILE_BYTES || total > MAX_EVIDENCE_TOTAL_BYTES {
            return Err(Error::invalid(INVALID_EVIDENCE));
        }

        let data = tokio::fs::read(file)
            .await
            .map_err(|error| Error::invalid(format!("Cannot read evidence file {name}: {error}")))?;

        parts.push(MultipartPart {
            name: name.clone(),
            file_name: Some(name),
            content_type: mime.to_owned(),
            data,
        });
    }

    Ok(parts)
}

impl PayPalClient {
    /// List disputes (`listDisputes()`): `GET /v1/customer/disputes`.
    ///
    /// `page_size` comes from the handle (capped at 50). Filters such as `dispute_state` or
    /// `start_time`; give several values as one comma-separated string.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_disputes(&self, filters: &[(&str, &str)]) -> Result<Value> {
        let request = filters.iter().fold(
            ApiRequest::get("v1/customer/disputes").query("page_size", self.page_size().clamp(1, 50)),
            |request, (key, value)| request.query(key, value),
        );

        self.json(request).await
    }

    /// Patch a dispute (`updateDispute()`). Returns the follow-up link (202) or `{}` (204).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_dispute(&self, dispute_id: &str, patch: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::patch(format!("v1/customer/disputes/{}", seg(dispute_id))).json(patch)?)
            .await
    }

    /// Show a dispute (`showDisputeDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown dispute.
    pub async fn show_dispute_details(&self, dispute_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!("v1/customer/disputes/{}", seg(dispute_id))))
            .await
    }

    async fn dispute_action(&self, dispute_id: &str, action: &str, body: &Value) -> Result<Value> {
        self.json(ApiRequest::post(format!("v1/customer/disputes/{}/{action}", seg(dispute_id))).json(body)?)
            .await
    }

    async fn dispute_documents(
        &self,
        dispute_id: &str,
        action: &str,
        files: &[&Path],
        input: Option<Value>,
    ) -> Result<Value> {
        let mut parts = Vec::new();

        if let Some(input) = input {
            parts.push(MultipartPart {
                name: "input".to_owned(),
                file_name: None,
                content_type: "application/json".to_owned(),
                data: input.to_string().into_bytes(),
            });
        }

        parts.extend(evidence_parts(files).await?);

        let mut request = ApiRequest::post(format!("v1/customer/disputes/{}/{action}", seg(dispute_id)));
        request.body = Body::Multipart(parts);

        self.json(request).await
    }

    /// Acknowledge a returned item (`acknowledgeItemReturned()`); type `ITEM_RECEIVED`,
    /// `ITEM_NOT_RECEIVED` or `DAMAGED`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn acknowledge_item_returned(
        &self,
        dispute_id: &str,
        note: &str,
        acknowledgement_type: &str,
    ) -> Result<Value> {
        self.dispute_action(
            dispute_id,
            "acknowledge-return-item",
            &json!({ "note": note, "acknowledgement_type": acknowledgement_type }),
        )
        .await
    }

    /// Provide evidence files (`provideDisputeEvidence()`), as `multipart/form-data`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidArgument`] for unsupported or oversized files,
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn provide_dispute_evidence(
        &self,
        dispute_id: &str,
        files: &[&Path],
        evidences: Vec<Value>,
    ) -> Result<Value> {
        let input = (!evidences.is_empty()).then(|| json!({ "evidences": evidences }));

        self.dispute_documents(dispute_id, "provide-evidence", files, input)
            .await
    }

    /// Appeal a dispute (`appealDispute()`).
    ///
    /// # Errors
    ///
    /// See [`provide_dispute_evidence`](Self::provide_dispute_evidence).
    pub async fn appeal_dispute(&self, dispute_id: &str, files: &[&Path], evidences: Vec<Value>) -> Result<Value> {
        let input = (!evidences.is_empty()).then(|| json!({ "evidences": evidences }));

        self.dispute_documents(dispute_id, "appeal", files, input).await
    }

    /// Provide supporting information (`provideDisputeSupportingInfo()`).
    ///
    /// # Errors
    ///
    /// See [`provide_dispute_evidence`](Self::provide_dispute_evidence).
    pub async fn provide_dispute_supporting_info(
        &self,
        dispute_id: &str,
        notes: &str,
        files: &[&Path],
    ) -> Result<Value> {
        self.dispute_documents(
            dispute_id,
            "provide-supporting-info",
            files,
            Some(json!({ "notes": notes })),
        )
        .await
    }

    /// Make an offer (`makeOfferToResolveDispute()`); `offer_type` is `REFUND`,
    /// `REFUND_WITH_RETURN`, `REFUND_WITH_REPLACEMENT` or `REPLACEMENT_WITHOUT_REFUND` (which sends
    /// no amount). `extra` adds fields such as `return_shipping_address`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn make_offer_to_resolve_dispute(
        &self,
        dispute_id: &str,
        note: &str,
        amount: impl IntoDecimal,
        offer_type: &str,
        extra: Option<Map<String, Value>>,
    ) -> Result<Value> {
        let mut body = extra.unwrap_or_default();
        body.insert("note".to_owned(), json!(note));
        body.insert("offer_type".to_owned(), json!(offer_type));

        if offer_type != "REPLACEMENT_WITHOUT_REFUND" {
            body.insert(
                "offer_amount".to_owned(),
                json!(Money::new(amount.into_decimal()?, self.currency())),
            );
        }

        self.dispute_action(dispute_id, "make-offer", &Value::Object(body))
            .await
    }

    /// Escalate to a claim (`escalateDisputeToClaim()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn escalate_dispute_to_claim(&self, dispute_id: &str, note: &str) -> Result<Value> {
        self.dispute_action(dispute_id, "escalate", &json!({ "note": note }))
            .await
    }

    /// Accept the merchant's offer, as the buyer (`acceptDisputeOfferResolution()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn accept_dispute_offer_resolution(&self, dispute_id: &str, note: &str) -> Result<Value> {
        self.dispute_action(dispute_id, "accept-offer", &json!({ "note": note }))
            .await
    }

    /// Accept the claim (`acceptDisputeClaim()`); `accept_claim_type` defaults to `REFUND`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn accept_dispute_claim(
        &self,
        dispute_id: &str,
        note: &str,
        extra: Option<Map<String, Value>>,
    ) -> Result<Value> {
        let mut body = extra.unwrap_or_default();
        body.insert("note".to_owned(), json!(note));
        body.entry("accept_claim_type").or_insert_with(|| json!("REFUND"));

        self.dispute_action(dispute_id, "accept-claim", &Value::Object(body))
            .await
    }

    /// Move a sandbox dispute to the evidence stage (`updateDisputeStatus()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_dispute_status(&self, dispute_id: &str, merchant: bool) -> Result<Value> {
        let action = if merchant { "SELLER_EVIDENCE" } else { "BUYER_EVIDENCE" };

        self.dispute_action(dispute_id, "require-evidence", &json!({ "action": action }))
            .await
    }

    /// Settle a sandbox dispute (`settleDispute()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn settle_dispute(&self, dispute_id: &str, merchant: bool) -> Result<Value> {
        let outcome = if merchant { "SELLER_FAVOR" } else { "BUYER_FAVOR" };

        self.dispute_action(dispute_id, "adjudicate", &json!({ "adjudication_outcome": outcome }))
            .await
    }

    /// Decline the merchant's offer, as the buyer (`declineDisputeOfferResolution()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn decline_dispute_offer_resolution(&self, dispute_id: &str, note: &str) -> Result<Value> {
        self.dispute_action(dispute_id, "deny-offer", &json!({ "note": note }))
            .await
    }

    /// Message the other party (`sendDisputeMessage()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn send_dispute_message(&self, dispute_id: &str, message: &str) -> Result<Value> {
        self.dispute_action(dispute_id, "send-message", &json!({ "message": message }))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_types_follow_paypal_rules() {
        assert_eq!(evidence_mime_type("a.PDF"), Some("application/pdf"));
        assert_eq!(evidence_mime_type("a.jpeg"), Some("image/jpeg"));
        assert_eq!(evidence_mime_type("a.txt"), None);
        assert_eq!(evidence_mime_type("noext"), None);
    }
}
