//! What keeps one caller, or a crowd, from wearing the API out.
//!
//! - A per-caller rate limit on every route ([`check`]), with tighter ones on what is expensive (text search runs
//!   `LIKE` over document bodies) and on writes. A caller is the signed-in address the gate forwarded, else the
//!   address the proxy saw, else one shared bucket. Over a limit: 429 with `Retry-After`.
//! - A cap on requests being answered at once ([`admit`]): past it the API answers 503 straight away instead of
//!   queueing work it can't finish. Database calls block a thread each, so this is what bounds threads.
//! - Request bodies are small ([`MAX_BODY_BYTES`]); the API takes no uploads.
//!
//! The database's own statement timeout (`ContentStore::serving`) ends a query that runs away. Everything here is in
//! memory and per process: with one API pod that is the whole picture.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{MatchedPath, Request};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::access::EMAIL_HEADER;
use crate::metrics;

/// The largest request body taken anywhere (the two JSON bodies are a few hundred bytes).
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// Requests answered at once, across all callers.
pub const MAX_IN_FLIGHT: usize = 64;
/// The window every rate limit counts over.
pub const WINDOW: Duration = Duration::from_secs(60);
/// Callers remembered at once, per limit.
const MAX_CALLERS: usize = 10_000;

/// A rate limit: `per_window` requests per caller per [`WINDOW`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    /// The `limit` label of `workbook_limited_total`.
    pub name: &'static str,
    pub per_window: u32,
}

/// Every request. A manual page loads its text and every picture on it, so this is generous: it stops a script, not a
/// reader.
pub const ALL: Limit = Limit { name: "all", per_window: 1200 };
/// Text search over document bodies.
pub const SEARCH: Limit = Limit { name: "search", per_window: 60 };
/// Anything that changes something (invitations).
pub const WRITE: Limit = Limit { name: "write", per_window: 30 };
/// Reports from the web and the iPhone app (`client_events`).
pub const CLIENT_EVENTS: Limit = Limit { name: "client_events", per_window: 30 };

/// The tighter limit a request also counts against, by method and route template.
fn extra(method: &Method, route: &str) -> Option<Limit> {
    if route == "/v1/client-events" {
        // Counted by its own handler, which answers in its own words.
        None
    } else if route.ends_with("/search") {
        Some(SEARCH)
    } else if method == Method::POST || method == Method::DELETE || method == Method::PUT || method == Method::PATCH {
        Some(WRITE)
    } else {
        None
    }
}

/// What to count a caller's requests against: the signed-in address the gate forwarded, else the address the proxy
/// saw (the last entry of `X-Forwarded-For`), else one shared bucket.
pub fn caller_key(headers: &HeaderMap) -> String {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    header(EMAIL_HEADER)
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .or_else(|| header("x-forwarded-for").and_then(|v| v.rsplit(',').next().map(|ip| ip.trim().to_string())))
        .map(|key| key.chars().take(254).collect())
        .unwrap_or_default()
}

/// Counts one request by `key` against `limit`. `Err` with the seconds until the window ends when it is over.
pub fn allow(limit: Limit, key: &str, now: Instant) -> Result<(), u64> {
    static SEEN: OnceLock<Mutex<HashMap<(&'static str, String), (Instant, u32)>>> = OnceLock::new();
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() >= MAX_CALLERS {
        seen.retain(|_, (started, _)| now.duration_since(*started) < WINDOW);
        if seen.len() >= MAX_CALLERS {
            return Err(WINDOW.as_secs());
        }
    }
    let entry = seen.entry((limit.name, key.to_string())).or_insert((now, 0));
    if now.duration_since(entry.0) >= WINDOW {
        *entry = (now, 0);
    }
    entry.1 = entry.1.saturating_add(1);
    if entry.1 <= limit.per_window {
        Ok(())
    } else {
        Err((WINDOW - now.duration_since(entry.0)).as_secs().max(1))
    }
}

/// 429, saying when to come back.
pub fn too_many(limit: Limit, retry_after: u64) -> Response {
    metrics::limited(limit.name);
    let mut response = (StatusCode::TOO_MANY_REQUESTS, "Too many requests; try again in a minute.").into_response();
    response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(retry_after));
    response
}

/// The rate limits, as a layer inside `api::observe` (so a refusal is logged and counted like any answer).
pub async fn check(request: Request, next: Next) -> Response {
    // A CORS preflight is answered by the CORS layer; the pod's probes aren't a caller.
    if request.method() == Method::OPTIONS || request.uri().path() == "/healthz" {
        return next.run(request).await;
    }
    let key = caller_key(request.headers());
    let now = Instant::now();
    if let Err(wait) = allow(ALL, &key, now) {
        return too_many(ALL, wait);
    }
    let route = request.extensions().get::<MatchedPath>().map(|m| m.as_str()).unwrap_or("");
    if let Some(limit) = extra(request.method(), route) {
        if let Err(wait) = allow(limit, &key, now) {
            return too_many(limit, wait);
        }
    }
    next.run(request).await
}

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

struct Admitted;

impl Drop for Admitted {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
    }
}

fn enter(max: usize) -> Option<Admitted> {
    if IN_FLIGHT.fetch_add(1, Ordering::Relaxed) >= max {
        IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
        None
    } else {
        Some(Admitted)
    }
}

/// The cap on requests answered at once: past [`MAX_IN_FLIGHT`], 503 straight away.
pub async fn admit(request: Request, next: Next) -> Response {
    if request.uri().path() == "/healthz" {
        return next.run(request).await;
    }
    let Some(_admitted) = enter(MAX_IN_FLIGHT) else {
        metrics::limited("busy");
        let mut response = (StatusCode::SERVICE_UNAVAILABLE, "Workbook is busy; try again in a moment.").into_response();
        response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(2u64));
        return response;
    };
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_each_caller_on_their_own() {
        let limit = Limit { name: "test_each", per_window: 3 };
        let now = Instant::now();
        for _ in 0..3 {
            assert_eq!(allow(limit, "a@example.com", now), Ok(()));
        }
        assert_eq!(allow(limit, "a@example.com", now + Duration::from_secs(20)), Err(40));
        assert_eq!(allow(limit, "b@example.com", now), Ok(()));
        assert_eq!(allow(limit, "a@example.com", now + WINDOW), Ok(()));
    }

    #[test]
    fn limits_are_counted_apart() {
        let (one, other) = (Limit { name: "test_one", per_window: 1 }, Limit { name: "test_other", per_window: 1 });
        let now = Instant::now();
        assert!(allow(one, "a@example.com", now).is_ok());
        assert!(allow(other, "a@example.com", now).is_ok());
        assert!(allow(one, "a@example.com", now).is_err());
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

    #[test]
    fn search_and_writes_have_limits_of_their_own() {
        assert_eq!(extra(&Method::GET, "/v1/vehicles/:year/:model/documents/search"), Some(SEARCH));
        assert_eq!(extra(&Method::POST, "/v1/workshop_literature/search"), Some(SEARCH));
        assert_eq!(extra(&Method::POST, "/v1/invitations"), Some(WRITE));
        assert_eq!(extra(&Method::DELETE, "/v1/invitations/:email"), Some(WRITE));
        assert_eq!(extra(&Method::POST, "/v1/client-events"), None);
        assert_eq!(extra(&Method::GET, "/v1/vehicles"), None);
    }

    #[test]
    fn turns_requests_away_past_the_cap() {
        // Other tests don't touch IN_FLIGHT, so the count here is this test's own.
        let held: Vec<_> = (0..2).map(|_| enter(2).expect("room")).collect();
        assert!(enter(2).is_none());
        drop(held);
        assert!(enter(2).is_some());
    }
}
