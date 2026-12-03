//! Prometheus metrics.
//!
//! Everything goes through the `metrics` facade, so recording is a no-op until [`install`] has run (tests, the
//! loaders). `/metrics` is served by a listener of its own ([`spawn_listener`], `WORKBOOK_METRICS_ADDR`), never by
//! the public router and never through an Ingress.
//!
//! Label values come from fixed lists or from the code (route templates, access outcomes): never an email address,
//! a document id or anything else a caller sent.

use metrics::{counter, describe_counter, describe_gauge, describe_histogram, gauge, histogram};
use metrics_exporter_prometheus::{Matcher, PrometheusBuilder, PrometheusHandle};
use sqlx::AnyPool;
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

pub const DEFAULT_ADDR: &str = "0.0.0.0:9090";

const HTTP_REQUESTS: &str = "workbook_http_requests_total";
const HTTP_DURATION: &str = "workbook_http_request_duration_seconds";
const HTTP_IN_FLIGHT: &str = "workbook_http_in_flight";
const ACCESS: &str = "workbook_access_total";
const DB_UP: &str = "workbook_db_up";
const DB_POOL_SIZE: &str = "workbook_db_pool_size";
const DB_POOL_IDLE: &str = "workbook_db_pool_idle";
const DB_POOL_MAX: &str = "workbook_db_pool_max";
const DB_POOL_ACQUIRE: &str = "workbook_db_pool_acquire_seconds";
const VEHICLES: &str = "workbook_vehicles";
const DOCUMENTS: &str = "workbook_documents";
const INVITATIONS: &str = "workbook_invitations";
const BUILD_INFO: &str = "workbook_build_info";
const LIMITED: &str = "workbook_limited_total";
const CLIENT_EVENTS: &str = "workbook_client_events_total";
const CLIENT_VITAL_SECONDS: &str = "workbook_client_vital_seconds";
const CLIENT_CLS: &str = "workbook_client_cls";

/// 5 ms … 30 s: most requests are a query or two; a large illustration or a search is the long tail.
const HTTP_BUCKETS: &[f64] = &[0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0];
/// LCP and INP as the browser measured them: "good" ends at 2.5 s for LCP and 0.2 s for INP.
const VITAL_SECONDS_BUCKETS: &[f64] = &[0.05, 0.1, 0.2, 0.35, 0.5, 1.0, 1.5, 2.5, 4.0, 6.0, 10.0, 30.0];
/// Cumulative layout shift has no unit: "good" ends at 0.1, "poor" starts at 0.25.
const CLS_BUCKETS: &[f64] = &[0.01, 0.025, 0.05, 0.1, 0.15, 0.25, 0.5, 1.0, 2.0];

/// The released version (`api/VERSION`).
pub fn version() -> &'static str {
    include_str!("../VERSION").trim()
}

static HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();

/// Install the process's recorder (once; later calls return the same handle) and describe the metrics.
pub fn install() -> &'static PrometheusHandle {
    HANDLE.get_or_init(|| {
        let handle = PrometheusBuilder::new()
            .set_buckets_for_metric(Matcher::Full(HTTP_DURATION.into()), HTTP_BUCKETS)
            .and_then(|b| b.set_buckets_for_metric(Matcher::Full(CLIENT_VITAL_SECONDS.into()), VITAL_SECONDS_BUCKETS))
            .and_then(|b| b.set_buckets_for_metric(Matcher::Full(CLIENT_CLS.into()), CLS_BUCKETS))
            .and_then(|b| b.set_buckets(HTTP_BUCKETS))
            .expect("bucket lists are not empty")
            .install_recorder()
            .expect("the metrics recorder is installed once per process");
        describe();
        gauge!(BUILD_INFO, "version" => version()).set(1.0);
        handle
    })
}

fn describe() {
    describe_counter!(HTTP_REQUESTS, "Requests answered, by method, route template and status");
    describe_histogram!(HTTP_DURATION, "Time to answer a request, by method and route template");
    describe_gauge!(HTTP_IN_FLIGHT, "Requests being answered right now");
    describe_counter!(
        ACCESS,
        "Requests by who was asking: owner | invited | open (let in), stranger | locked | unknown (turned away), error"
    );
    describe_counter!(
        LIMITED,
        "Requests turned away by a limit: all | search | write | client_events (a caller's rate, 429), busy (too many at once, 503)"
    );
    describe_gauge!(DB_UP, "1 when the sampler got a database connection at its last try, else 0");
    describe_gauge!(DB_POOL_SIZE, "Database connections open");
    describe_gauge!(DB_POOL_IDLE, "Database connections open and idle");
    describe_gauge!(DB_POOL_MAX, "The most database connections the pool will open");
    describe_gauge!(DB_POOL_ACQUIRE, "How long the sampler waited for a connection from the pool at its last sample");
    describe_gauge!(VEHICLES, "Vehicles in the library");
    describe_gauge!(DOCUMENTS, "Documents in the library");
    describe_gauge!(INVITATIONS, "Invited people, by state (pending = hasn't signed in yet | accepted)");
    describe_counter!(
        CLIENT_EVENTS,
        "Events the web and the iPhone app reported, by client (web | ios) and kind (error | crash | hang | vital | api_error)"
    );
    describe_histogram!(CLIENT_VITAL_SECONDS, "Web vitals measured in time, by client and name (LCP | INP)");
    describe_histogram!(CLIENT_CLS, "Cumulative layout shift the web reported, by client");
    describe_gauge!(BUILD_INFO, "Always 1; the version label names the running build");
}

/// The current scrape payload ("" before [`install`]).
pub fn render() -> String {
    HANDLE.get().map(PrometheusHandle::render).unwrap_or_default()
}

/// Where to serve `/metrics`: `WORKBOOK_METRICS_ADDR`, `0.0.0.0:9090` when unset, nowhere when set to "".
pub fn listen_addr() -> Option<String> {
    addr_from(std::env::var("WORKBOOK_METRICS_ADDR").ok())
}

fn addr_from(var: Option<String>) -> Option<String> {
    match var {
        None => Some(DEFAULT_ADDR.to_string()),
        Some(v) if v.trim().is_empty() => None,
        Some(v) => Some(v.trim().to_string()),
    }
}

/// The metrics listener's whole router: `GET /metrics` and nothing else.
pub fn router() -> axum::Router {
    axum::Router::new().route("/metrics", axum::routing::get(|| async { render() }))
}

/// Install the recorder and, unless `WORKBOOK_METRICS_ADDR` is empty, serve `/metrics` there in the background. A
/// port that can't be bound is logged, not fatal: the API is worth more than its metrics.
pub async fn spawn_listener() {
    let handle = install();
    // Histograms keep their samples until the recorder's upkeep drains them.
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            handle.run_upkeep();
        }
    });
    let Some(addr) = listen_addr() else {
        tracing::info!("metrics listener off (WORKBOOK_METRICS_ADDR is empty)");
        return;
    };
    match tokio::net::TcpListener::bind(&addr).await {
        Ok(listener) => {
            tracing::info!(%addr, "metrics at /metrics");
            tokio::spawn(async move {
                if let Err(error) = axum::serve(listener, router()).await {
                    tracing::warn!(%error, "metrics listener stopped");
                }
            });
        }
        Err(error) => tracing::warn!(%addr, %error, "metrics listener not started"),
    }
}

// ── HTTP ─────────────────────────────────────────────────────────────────────

/// The route label of a request: the router's template (`/v1/vehicles/:year/:model`), never the path itself. A
/// request no route matched is `unmatched`.
pub fn route_label(matched: Option<&str>) -> String {
    matched.unwrap_or("unmatched").to_string()
}

fn method_label(method: &axum::http::Method) -> &'static str {
    match method.as_str() {
        "GET" => "GET",
        "POST" => "POST",
        "PUT" => "PUT",
        "PATCH" => "PATCH",
        "DELETE" => "DELETE",
        "HEAD" => "HEAD",
        "OPTIONS" => "OPTIONS",
        _ => "OTHER",
    }
}

/// Counts a request as in flight until dropped (also when the client goes away mid-request).
pub struct InFlight(());

pub fn in_flight() -> InFlight {
    gauge!(HTTP_IN_FLIGHT).increment(1.0);
    InFlight(())
}

impl Drop for InFlight {
    fn drop(&mut self) {
        gauge!(HTTP_IN_FLIGHT).decrement(1.0);
    }
}

pub fn http_request(method: &axum::http::Method, route: &str, status: u16, took: Duration) {
    let method = method_label(method);
    counter!(HTTP_REQUESTS, "method" => method, "route" => route.to_string(), "status" => status.to_string())
        .increment(1);
    histogram!(HTTP_DURATION, "method" => method, "route" => route.to_string()).record(took.as_secs_f64());
}

/// Who was asking, as the access check saw them. `outcome` is one of a fixed list (see `api::guard`).
pub fn access(outcome: &'static str) {
    counter!(ACCESS, "outcome" => outcome).increment(1);
}

/// A request turned away by a limit (`limits.rs`). `limit` is one of a fixed list.
pub fn limited(limit: &'static str) {
    counter!(LIMITED, "limit" => limit).increment(1);
}

// ── Clients ──────────────────────────────────────────────────────────────────

/// An event a client reported (`POST /v1/client-events`). Both labels come from fixed lists.
pub fn client_event(client: &'static str, kind: &'static str) {
    counter!(CLIENT_EVENTS, "client" => client, "kind" => kind).increment(1);
}

/// A web vital. LCP and INP arrive in milliseconds and are kept in seconds; CLS has no unit. Any other name, and a
/// value that isn't a number of zero or more, is counted as an event and nothing else. True when it was recorded.
pub fn client_vital(client: &'static str, name: &str, value: f64) -> bool {
    if !value.is_finite() || value < 0.0 {
        return false;
    }
    match name {
        "LCP" => histogram!(CLIENT_VITAL_SECONDS, "client" => client, "name" => "LCP").record(value / 1000.0),
        "INP" => histogram!(CLIENT_VITAL_SECONDS, "client" => client, "name" => "INP").record(value / 1000.0),
        "CLS" => histogram!(CLIENT_CLS, "client" => client).record(value),
        _ => return false,
    }
    true
}

// ── Samplers ─────────────────────────────────────────────────────────────────

/// Every 15 s: whether the database answers, the pool's size and idle connections, and how long a connection took
/// to get. The API boots and keeps running with the database down, so this gauge is how that shows.
pub async fn sample_pool(db: AnyPool) {
    let mut tick = tokio::time::interval(Duration::from_secs(15));
    loop {
        tick.tick().await;
        let started = Instant::now();
        let conn = tokio::time::timeout(Duration::from_secs(5), db.acquire()).await;
        let up = matches!(conn, Ok(Ok(_)));
        gauge!(DB_UP).set(if up { 1.0 } else { 0.0 });
        gauge!(DB_POOL_ACQUIRE).set(started.elapsed().as_secs_f64());
        drop(conn);
        gauge!(DB_POOL_SIZE).set(db.size() as f64);
        gauge!(DB_POOL_IDLE).set(db.num_idle() as f64);
        gauge!(DB_POOL_MAX).set(db.options().get_max_connections() as f64);
    }
}

async fn count(db: &AnyPool, sql: &'static str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(sql).fetch_one(db).await
}

/// Read the library and invitation gauges once.
pub async fn sample_product(db: &AnyPool) -> Result<(), sqlx::Error> {
    gauge!(VEHICLES).set(count(db, "SELECT count(*) FROM vehicles").await? as f64);
    gauge!(DOCUMENTS).set(count(db, "SELECT count(*) FROM documents").await? as f64);
    let accepted = count(db, "SELECT count(*) FROM invitations WHERE accepted_at IS NOT NULL").await?;
    let pending = count(db, "SELECT count(*) FROM invitations WHERE accepted_at IS NULL").await?;
    gauge!(INVITATIONS, "state" => "accepted").set(accepted as f64);
    gauge!(INVITATIONS, "state" => "pending").set(pending as f64);
    Ok(())
}

/// The library and invitation gauges every five minutes (and once at start).
pub async fn product_loop(db: AnyPool) {
    let mut tick = tokio::time::interval(Duration::from_secs(300));
    loop {
        tick.tick().await;
        if let Err(error) = sample_product(&db).await {
            tracing::warn!(%error, "couldn't read the library gauges");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_templates() {
        assert_eq!(route_label(Some("/v1/vehicles/:year/:model")), "/v1/vehicles/:year/:model");
        assert_eq!(route_label(None), "unmatched");
    }

    #[test]
    fn methods_are_a_fixed_list() {
        use axum::http::Method;
        assert_eq!(method_label(&Method::GET), "GET");
        assert_eq!(method_label(&Method::from_bytes(b"PROPFIND").unwrap()), "OTHER");
    }

    #[test]
    fn listener_address() {
        assert_eq!(addr_from(None).as_deref(), Some(DEFAULT_ADDR));
        assert_eq!(addr_from(Some("".into())), None);
        assert_eq!(addr_from(Some("  ".into())), None);
        assert_eq!(addr_from(Some("127.0.0.1:9191".into())).as_deref(), Some("127.0.0.1:9191"));
    }

    #[test]
    fn vitals_take_known_names_and_real_numbers() {
        assert!(client_vital("web", "LCP", 1200.0));
        assert!(client_vital("web", "CLS", 0.02));
        assert!(!client_vital("web", "TTFB", 100.0));
        assert!(!client_vital("web", "LCP", f64::NAN));
        assert!(!client_vital("web", "LCP", -1.0));
    }
}
