//! Webhook management and events (`WebHooks`, `WebHooksEvents`).
//!
//! <https://developer.paypal.com/docs/api/webhooks/v1/>

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::client::{ApiRequest, PayPalClient, seg};
use crate::error::{Error, Result};

impl PayPalClient {
    /// Subscribe a URL to events (`createWebHook()`): `POST /v1/notifications/webhooks`.
    ///
    /// `events` are names such as `PAYMENT.CAPTURE.COMPLETED`, or `*` for all.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn create_webhook(&self, url: &str, events: &[&str]) -> Result<Value> {
        let event_types: Vec<Value> = events.iter().map(|name| json!({ "name": name })).collect();
        let body = json!({ "url": url, "event_types": event_types });

        self.json(ApiRequest::post("v1/notifications/webhooks").json(&body)?)
            .await
    }

    /// List webhooks (`listWebHooks()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_webhooks(&self) -> Result<Value> {
        self.json(ApiRequest::get("v1/notifications/webhooks")).await
    }

    /// Delete a webhook (`deleteWebHook()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn delete_webhook(&self, webhook_id: &str) -> Result<()> {
        self.unit(ApiRequest::delete(format!(
            "v1/notifications/webhooks/{}",
            seg(webhook_id)
        )))
        .await
    }

    /// Patch a webhook (`updateWebHook()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn update_webhook(&self, webhook_id: &str, patch: &impl Serialize) -> Result<Value> {
        self.json(ApiRequest::patch(format!("v1/notifications/webhooks/{}", seg(webhook_id))).json(patch)?)
            .await
    }

    /// Show a webhook (`showWebHookDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown webhook.
    pub async fn show_webhook_details(&self, webhook_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/notifications/webhooks/{}",
            seg(webhook_id)
        )))
        .await
    }

    /// List the event types a webhook subscribes to (`listWebHookEvents()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown webhook.
    pub async fn list_webhook_events(&self, webhook_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/notifications/webhooks/{}/event-types",
            seg(webhook_id)
        )))
        .await
    }

    /// List every available event type (`listEventTypes()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_event_types(&self) -> Result<Value> {
        self.json(ApiRequest::get("v1/notifications/webhooks-event-types"))
            .await
    }

    /// List event notifications (`listEvents()`); filters such as `event_type`, `start_time`,
    /// `page_size`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn list_events(&self, filters: &[(&str, &str)]) -> Result<Value> {
        let request = filters.iter().fold(
            ApiRequest::get("v1/notifications/webhooks-events"),
            |request, (key, value)| request.query(key, value),
        );

        self.json(request).await
    }

    /// Show an event notification (`showEventDetails()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] for an unknown event.
    pub async fn show_event_details(&self, event_id: &str) -> Result<Value> {
        self.json(ApiRequest::get(format!(
            "v1/notifications/webhooks-events/{}",
            seg(event_id)
        )))
        .await
    }

    /// Resend an event to some webhooks (`resendEventNotification()`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::Api`] when PayPal refuses it.
    pub async fn resend_event_notification(&self, event_id: &str, webhook_ids: &[&str]) -> Result<Value> {
        let request = ApiRequest::post(format!("v1/notifications/webhooks-events/{}/resend", seg(event_id)))
            .json(&json!({ "webhook_ids": webhook_ids }))?;

        self.json(request).await
    }

    /// Send a sample event (`simulateWebHookEvent()`): `POST /v1/notifications/simulate-event`.
    ///
    /// Either `webhook_id` or `url` is required.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidArgument`] when both are missing, [`crate::Error::Api`] when
    /// PayPal refuses it.
    pub async fn simulate_webhook_event(
        &self,
        event_type: &str,
        webhook_id: Option<&str>,
        url: Option<&str>,
        resource_version: Option<&str>,
    ) -> Result<Value> {
        let webhook_id = webhook_id.filter(|id| !id.is_empty());
        let url = url.filter(|url| !url.is_empty());

        if webhook_id.is_none() && url.is_none() {
            return Err(Error::invalid(
                "Either a webhook ID or a URL is required to simulate a webhook event.",
            ));
        }

        let mut body = Map::new();
        for (key, value) in [
            ("webhook_id", webhook_id),
            ("url", url),
            ("event_type", Some(event_type)),
            ("resource_version", resource_version.filter(|v| !v.is_empty())),
        ] {
            if let Some(value) = value {
                body.insert(key.to_owned(), json!(value));
            }
        }

        self.json(ApiRequest::post("v1/notifications/simulate-event").json(&body)?)
            .await
    }
}
