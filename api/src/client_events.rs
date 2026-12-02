//! What the web and the iPhone app report about themselves: errors, crashes, hangs, failed API calls and web
//! vitals (`POST /v1/client-events`). Each event becomes one log line and a count; nothing is stored. It sits
//! outside the access check (a person who isn't invited can still have a broken page), behind the sign-in gate
//! like everything else, with a per-caller rate limit. The event's own log line carries no address; the
//! request line beside it (same request id) says who sent it.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_derive::Deserialize;

use crate::access::EMAIL_HEADER;
use crate::metrics;

/// The largest body taken.
pub const MAX_BODY_BYTES: usize = 16 * 1024;
/// Events one caller may send per [`WINDOW`].
pub const LIMIT: u32 = 30;
pub const WINDOW: Duration = Duration::from_secs(60);
/// Callers remembered at once.
const MAX_CALLERS: usize = 10_000;

const MAX_MESSAGE: usize = 2_000;
const MAX_STACK: usize = 8_000;
const MAX_ROUTE: usize = 300;
const MAX_SHORT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Client {
    Web,
    Ios,
}

impl Client {
    fn as_str(self) -> &'static str {
        match self {
            Client::Web => "web",
            Client::Ios => "ios",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Error,
    Crash,
    Hang,
    Vital,
    ApiError,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Error => "error",
            Kind::Crash => "crash",
            Kind::Hang => "hang",
            Kind::Vital => "vital",
            Kind::ApiError => "api_error",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ClientEvent {
    pub client: Client,
    pub kind: Kind,
    /// What happened. Cut to 2,000 characters.
    pub message: String,
    /// Cut to 8,000 characters.
    pub stack: Option<String>,
    /// The page or screen it happened on, with its ids taken out.
    pub route: Option<String>,
    pub app_version: String,
    pub os: Option<String>,
    /// The `X-Request-Id` of the API call this is about. Dropped unless it is a UUID.
    pub request_id: Option<String>,
    /// For a vital: LCP, INP or CLS.
    pub name: Option<String>,
    /// For a vital: milliseconds for LCP and INP, the score for CLS.
    pub value: Option<f64>,
}

/// Takes one event. The body is read as JSON whatever its content type (so `navigator.sendBeacon` works).
pub async fn report(headers: HeaderMap, body: Bytes) -> Response {
    if !allow(&caller_key(&headers), Instant::now()) {
        return (StatusCode::TOO_MANY_REQUESTS, "Too many reports; try again in a minute.").into_response();
    }
    let event: ClientEvent = match serde_json::from_slice(&body) {
        Ok(event) => event,
        Err(e) if e.is_data() => return (StatusCode::UNPROCESSABLE_ENTITY, e.to_string()).into_response(),
        Err(e) => return (StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")).into_response(),
    };

    let (client, kind) = (event.client.as_str(), event.kind.as_str());
    let message = clip(event.message, MAX_MESSAGE);
    let stack = event.stack.map(|s| clip(s, MAX_STACK)).unwrap_or_default();
    let route = event.route.map(|s| clip(s, MAX_ROUTE)).unwrap_or_default();
    let app_version = clip(event.app_version, MAX_SHORT);
    let os = event.os.map(|s| clip(s, MAX_SHORT)).unwrap_or_default();
    let name = event.name.map(|s| clip(s, MAX_SHORT)).unwrap_or_default();
    let client_request_id = event.request_id
        .and_then(|id| uuid::Uuid::parse_str(id.trim()).ok())
        .map(|id| id.to_string())
        .unwrap_or_default();

    metrics::client_event(client, kind);
    if event.kind == Kind::Vital {
        if let Some(value) = event.value {
            metrics::client_vital(client, &name, value);
        }
        tracing::info!(client, kind, text = %message, %route, %app_version, %os, %name, value = event.value,
            %client_request_id, "client event");
    } else {
        tracing::warn!(client, kind, text = %message, %stack, %route, %app_version, %os, %client_request_id, "client event");
    }
    StatusCode::NO_CONTENT.into_response()
}

/// The first `max` characters.
fn clip(text: String, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => text[..end].to_string(),
        None => text,
    }
}

/// What to count a caller's reports against: the signed-in address the gate forwarded, else the address the proxy
/// saw (the last entry of `X-Forwarded-For`), else one shared bucket.
fn caller_key(headers: &HeaderMap) -> String {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    header(EMAIL_HEADER)
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .or_else(|| header("x-forwarded-for").and_then(|v| v.rsplit(',').next().map(|ip| ip.trim().to_string())))
        .unwrap_or_default()
}

fn allow(key: &str, now: Instant) -> bool {
    static SEEN: OnceLock<Mutex<HashMap<String, (Instant, u32)>>> = OnceLock::new();
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap();
    if seen.len() >= MAX_CALLERS {
        seen.retain(|_, (started, _)| now.duration_since(*started) < WINDOW);
        if seen.len() >= MAX_CALLERS {
            return false;
        }
    }
    let entry = seen.entry(key.to_string()).or_insert((now, 0));
    if now.duration_since(entry.0) >= WINDOW {
        *entry = (now, 0);
    }
    entry.1 += 1;
    entry.1 <= LIMIT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_by_character() {
        assert_eq!(clip("héllo".into(), 2), "hé");
        assert_eq!(clip("hi".into(), 5), "hi");
    }

    #[test]
    fn limits_each_caller_on_their_own() {
        let now = Instant::now();
        for _ in 0..LIMIT {
            assert!(allow("limit-a@example.com", now));
        }
        assert!(!allow("limit-a@example.com", now));
        assert!(allow("limit-b@example.com", now));
        assert!(allow("limit-a@example.com", now + WINDOW));
    }

    #[test]
    fn counts_against_the_signed_in_address_first() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "203.0.113.9, 10.0.0.1".parse().unwrap());
        assert_eq!(caller_key(&headers), "10.0.0.1");
        headers.insert(EMAIL_HEADER, " Pat@Example.com".parse().unwrap());
        assert_eq!(caller_key(&headers), "pat@example.com");
        assert_eq!(caller_key(&HeaderMap::new()), "");
    }
}
