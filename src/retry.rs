//! The retry policy (`RetryPolicy`): which failures are retried and how long to wait.

use std::time::{Duration, SystemTime};

use crate::error::TransportErrorKind;

/// Retry rules, the same as the PHP package's Guzzle middleware.
///
/// - Retried: connection errors, HTTP 5xx, and HTTP 429 unless `Retry-After` asks for more than
///   [`max_retry_after`](Self::max_retry_after).
/// - Only when safe: `GET`, `HEAD`, `PUT`, `DELETE` and `OPTIONS` always; `POST` and `PATCH` only
///   with a `PayPal-Request-Id` (so PayPal deduplicates them), for the OAuth token request, or
///   when the connection failed before anything was sent. A retry after a 5xx or a timeout could
///   otherwise capture or pay twice.
/// - Delay: `Retry-After` for 429 (capped), else exponential backoff from
///   [`base_delay`](Self::base_delay) (500 ms, 1 s, 2 s, 4 s) capped at [`max_delay`](Self::max_delay).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// How many times a request is resent; `0` disables retries.
    pub max_retries: u32,
    /// First backoff delay.
    pub base_delay: Duration,
    /// Longest backoff delay.
    pub max_delay: Duration,
    /// Longest `Retry-After` worth waiting for; larger values return the 429 to the caller.
    pub max_retry_after: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self::new(2)
    }
}

impl RetryPolicy {
    /// The PHP defaults with the given retry count.
    #[must_use]
    pub fn new(max_retries: u32) -> Self {
        Self {
            max_retries,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(8),
            max_retry_after: Duration::from_secs(10),
        }
    }

    /// No retries.
    #[must_use]
    pub fn none() -> Self {
        Self::new(0)
    }

    /// Set the backoff delays (tests use zero).
    #[must_use]
    pub fn delays(mut self, base: Duration, max: Duration) -> Self {
        self.base_delay = base;
        self.max_delay = max;
        self
    }

    /// Whether a request is safe to resend.
    #[must_use]
    pub fn is_safe_to_retry(method: &str, has_request_id: bool, path: &str) -> bool {
        matches!(
            method.to_ascii_uppercase().as_str(),
            "GET" | "HEAD" | "PUT" | "DELETE" | "OPTIONS"
        ) || has_request_id
            || path
                .split('?')
                .next()
                .is_some_and(|path| path.ends_with("/v1/oauth2/token"))
    }

    /// Decide whether to retry after a response with `status` (`retries` already done).
    ///
    /// Returns the delay before the next attempt, or `None` to give up.
    #[must_use]
    pub fn after_status(&self, retries: u32, safe: bool, status: u16, retry_after: Option<&str>) -> Option<Duration> {
        if retries >= self.max_retries || !safe {
            return None;
        }

        if status == 429 {
            return match retry_after.and_then(parse_retry_after) {
                Some(wait) if wait > self.max_retry_after => None,
                Some(wait) => Some(wait),
                None => Some(self.backoff(retries + 1)),
            };
        }

        (status >= 500).then(|| self.backoff(retries + 1))
    }

    /// Decide whether to retry after a transport error.
    #[must_use]
    pub fn after_error(&self, retries: u32, safe: bool, kind: TransportErrorKind) -> Option<Duration> {
        if retries >= self.max_retries {
            return None;
        }

        match kind {
            TransportErrorKind::Connect => Some(self.backoff(retries + 1)),
            TransportErrorKind::Timeout if safe => Some(self.backoff(retries + 1)),
            _ => None,
        }
    }

    /// Exponential backoff for the `attempt`th retry (1-based).
    #[must_use]
    pub fn backoff(&self, attempt: u32) -> Duration {
        let factor = 2u32.saturating_pow(attempt.saturating_sub(1));

        self.base_delay.saturating_mul(factor).min(self.max_delay)
    }
}

/// Parse a `Retry-After` header given in seconds or as an HTTP date.
#[must_use]
pub fn parse_retry_after(value: &str) -> Option<Duration> {
    let value = value.trim();

    if value.is_empty() {
        return None;
    }

    if let Ok(seconds) = value.parse::<i64>() {
        return Some(Duration::from_secs(u64::try_from(seconds.max(0)).unwrap_or(0)));
    }

    let at = jiff::fmt::rfc2822::parse(value).ok()?.timestamp();
    let at = SystemTime::try_from(at).ok()?;

    Some(at.duration_since(SystemTime::now()).unwrap_or(Duration::ZERO))
}
