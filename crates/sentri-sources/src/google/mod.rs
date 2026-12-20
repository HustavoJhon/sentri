//! Google OAuth 2.0 for installed apps and the Google Calendar API.
//!
//! Only fixed Google endpoints are contacted (overridable in tests). Tokens
//! travel in POST bodies and the `Authorization` header, never in URLs, and
//! are wrapped in [`Secret`] so they cannot end up in logs or `Debug`.

pub mod calendar;
pub mod event;
pub mod loopback;
pub mod oauth;

use std::fmt;
use std::time::Duration;

use url::Url;

/// A token or other credential: `Debug` and `Display` never show it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value, for the single place that has to send it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Where the Google APIs live (tests point them at a local mock).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub authorize: Url,
    pub token: Url,
    pub revoke: Url,
    /// Base of the Calendar API, ending in `/calendar/v3/`.
    pub calendar: Url,
}

impl Default for Endpoints {
    fn default() -> Self {
        let url = |s: &str| Url::parse(s).unwrap_or_else(|_| unreachable!("constant URL"));
        Self {
            authorize: url("https://accounts.google.com/o/oauth2/v2/auth"),
            token: url("https://oauth2.googleapis.com/token"),
            revoke: url("https://oauth2.googleapis.com/revoke"),
            calendar: url("https://www.googleapis.com/calendar/v3/"),
        }
    }
}

/// What went wrong talking to Google. Messages never contain tokens.
#[derive(Debug, thiserror::Error)]
pub enum GoogleError {
    #[error("could not reach Google: {0}")]
    Network(String),
    /// The access token expired or was revoked (401).
    #[error("Google rejected the access token")]
    Unauthorized,
    /// The refresh token is no longer valid: connect again.
    #[error("the Google authorization expired or was revoked; run `sentri calendar auth connect`")]
    InvalidGrant,
    /// The sync token expired (410): a full sync is needed.
    #[error("Google asks for a full synchronization")]
    Gone,
    #[error("the event no longer exists in Google Calendar")]
    NotFound,
    /// Changed in Google since it was read (412).
    #[error("the event changed in Google Calendar since it was read")]
    PreconditionFailed,
    /// An event with that id already exists (409).
    #[error("the event already exists in Google Calendar")]
    Duplicate,
    #[error("Google Calendar rate limit reached; try again later")]
    RateLimited { retry_after: Option<Duration> },
    #[error("Google refused the request ({status}): {reason}")]
    Refused { status: u16, reason: String },
    #[error("unexpected answer from Google: {0}")]
    Invalid(String),
    /// You declined on the consent page (or Google returned an error).
    #[error("authorization not granted: {0}")]
    Denied(String),
    /// The redirect did not carry the `state` sent: possible CSRF.
    #[error("the authorization answer did not match this request; nothing was saved")]
    StateMismatch,
    #[error("no answer from the browser in time; nothing was saved")]
    Timeout,
}

impl GoogleError {
    /// Worth retrying later without your intervention.
    pub const fn is_transient(&self) -> bool {
        matches!(self, Self::Network(_) | Self::RateLimited { .. })
            || matches!(self, Self::Refused { status, .. } if *status >= 500)
    }
}

impl From<reqwest::Error> for GoogleError {
    fn from(e: reqwest::Error) -> Self {
        // Without the URL: it may carry a page or sync token.
        Self::Network(e.without_url().to_string())
    }
}

/// The HTTP client used for Google (see [`client`]).
pub type Http = reqwest::Client;

/// Largest JSON answer accepted from Google.
const MAX_BODY: usize = 8 * 1024 * 1024;

/// An HTTPS client for Google: no redirects, short timeouts.
pub fn client() -> Result<reqwest::Client, GoogleError> {
    Ok(crate::tls::platform_roots(reqwest::Client::builder())
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("sentri/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

/// The `error.errors[0].reason` (Calendar) or `error` (OAuth) of a failed
/// answer.
fn reason(body: &serde_json::Value) -> String {
    let error = &body["error"];
    error["errors"][0]["reason"]
        .as_str()
        .or_else(|| error["status"].as_str())
        .or_else(|| error.as_str())
        .unwrap_or("")
        .chars()
        .take(100)
        .collect()
}

/// Reads a JSON answer, mapping Google's error statuses.
pub(crate) async fn json(response: reqwest::Response) -> Result<serde_json::Value, GoogleError> {
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
    if response
        .content_length()
        .is_some_and(|n| n > MAX_BODY as u64)
    {
        return Err(GoogleError::Invalid("answer too large".into()));
    }
    let bytes = response.bytes().await?;
    if bytes.len() > MAX_BODY {
        return Err(GoogleError::Invalid("answer too large".into()));
    }
    let body: serde_json::Value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .map_err(|_| GoogleError::Invalid(format!("not JSON (HTTP {status})")))?
    };
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let reason = reason(&body);
    Err(match (status, reason.as_str()) {
        (400, "invalid_grant") => GoogleError::InvalidGrant,
        (401, _) => GoogleError::Unauthorized,
        (403, "rateLimitExceeded" | "userRateLimitExceeded") | (429, _) => {
            GoogleError::RateLimited { retry_after }
        }
        (404, _) => GoogleError::NotFound,
        (409, _) => GoogleError::Duplicate,
        (410, _) => GoogleError::Gone,
        (412, _) => GoogleError::PreconditionFailed,
        _ => GoogleError::Refused { status, reason },
    })
}

/// Base64url without padding (RFC 4648 §5), for PKCE and `state`.
pub(crate) fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_print() {
        let s = Secret::new("ya29.very-secret");
        assert_eq!(format!("{s:?}"), "Secret(<redacted>)");
        assert_eq!(s.expose(), "ya29.very-secret");
    }

    #[test]
    fn base64url_matches_rfc_4648() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foob"), "Zm9vYg");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn reads_error_reasons() {
        let calendar = serde_json::json!({"error": {"errors": [{"reason": "rateLimitExceeded"}]}});
        assert_eq!(reason(&calendar), "rateLimitExceeded");
        let oauth = serde_json::json!({"error": "invalid_grant"});
        assert_eq!(reason(&oauth), "invalid_grant");
    }
}
