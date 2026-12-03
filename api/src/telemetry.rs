//! Traces: OTLP over gRPC to Tempo.
//!
//! Off unless `WORKBOOK_OTLP_ENDPOINT` is set and [`start`] ran (`api::serve`): no exporter is built, the spans below
//! aren't created and nothing is added to a log line. On, there is one span per request ([`request_started`],
//! `api::observe`) with child spans for the access check and other named steps ([`step`]), and every log line written
//! inside one carries the trace's id as `trace_id`, which is how Grafana gets from a log line to its trace and back.
//!
//! Span names and attributes come from the code (method, route template, step names) plus the request id and who the
//! access check found (owner | invited | stranger | …): never a path, a query string or an email address. Log events
//! don't become span events, except sqlx's slow statements (SQL text without its values).

use axum::http::HeaderMap;
use opentelemetry::{
    propagation::{Extractor, TextMapPropagator},
    trace::{Status, TraceContextExt, TraceId, TracerProvider as _},
    KeyValue,
};
use opentelemetry_sdk::{
    error::OTelSdkResult,
    propagation::TraceContextPropagator,
    trace::{Sampler, SdkTracerProvider, SpanData, SpanExporter},
    Resource,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tracing::{field::Empty, Span, Subscriber};
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::{filter::filter_fn, registry::LookupSpan, Layer};

/// The name traces are filed under. The same as the pod's `app` label, which is how a trace finds its logs.
pub const SERVICE: &str = "workbook-api";

/// A statement slower than this is logged by sqlx (as a warning) and shows up in its request's trace.
pub const SLOW_STATEMENT: Duration = Duration::from_millis(100);

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Whether this process exports traces.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The running exporter. Keep it until the process is done, then [`Telemetry::shutdown`].
pub struct Telemetry {
    provider: SdkTracerProvider,
}

/// Start exporting when `WORKBOOK_OTLP_ENDPOINT` is set; `None` (and nothing built) otherwise. Must run inside the
/// Tokio runtime. The connection is made lazily, so a collector that is down delays nothing here.
pub fn start() -> Option<Telemetry> {
    let endpoint = std::env::var("WORKBOOK_OTLP_ENDPOINT").ok()?;
    let endpoint = endpoint.trim();
    if endpoint.is_empty() {
        return None;
    }
    use opentelemetry_otlp::WithExportConfig;
    let exporter = match opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .with_timeout(Duration::from_secs(3))
        .build()
    {
        Ok(exporter) => exporter,
        Err(error) => {
            // Logging isn't set up yet (its layers need what this returns).
            eprintln!("traces off: WORKBOOK_OTLP_ENDPOINT can't be used: {error}");
            return None;
        }
    };
    let ratio = sample_ratio(std::env::var("WORKBOOK_TRACE_SAMPLE").ok().as_deref());
    // The batch processor has a thread of its own and a bounded queue: a span that doesn't fit is dropped, so a
    // collector that is slow or away never holds up a request.
    let provider = SdkTracerProvider::builder()
        .with_batch_exporter(Quiet::new(exporter))
        .with_sampler(Sampler::ParentBased(Box::new(Sampler::TraceIdRatioBased(ratio))))
        .with_resource(
            Resource::builder()
                .with_service_name(SERVICE)
                .with_attribute(KeyValue::new("service.version", crate::metrics::version()))
                .build(),
        )
        .build();
    ENABLED.store(true, Ordering::Relaxed);
    Some(Telemetry { provider })
}

/// `WORKBOOK_TRACE_SAMPLE`: the share of traces kept when the caller didn't decide (0 to 1; 1 when unset or
/// unreadable).
fn sample_ratio(var: Option<&str>) -> f64 {
    var.and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|r| r.is_finite())
        .map(|r| r.clamp(0.0, 1.0))
        .unwrap_or(1.0)
}

impl Telemetry {
    /// The layer that turns this crate's spans into exported ones.
    pub fn layer<S>(&self) -> impl Layer<S> + Send + Sync
    where
        S: Subscriber + for<'a> LookupSpan<'a> + Send + Sync,
    {
        layer(&self.provider)
    }

    /// Send what is still queued (a few seconds at most), then stop.
    pub async fn shutdown(self) {
        let provider = self.provider;
        // Blocks on the exporter's thread. A failure was already reported by `Quiet`.
        let _ = tokio::task::spawn_blocking(move || provider.shutdown()).await;
    }
}

fn layer<S>(provider: &SdkTracerProvider) -> impl Layer<S> + Send + Sync
where
    S: Subscriber + for<'a> LookupSpan<'a> + Send + Sync,
{
    tracing_opentelemetry::layer()
        .with_tracer(provider.tracer(SERVICE))
        .with_location(false)
        .with_threads(false)
        .with_tracked_inactivity(false)
        // Only our own spans (a dependency's could name a URL), and of the log events only slow statements: the rest
        // stays in the logs, one `trace_id` away.
        .with_filter(filter_fn(|meta| {
            if meta.is_span() {
                meta.target().starts_with("workbook")
            } else {
                meta.target().starts_with("sqlx")
            }
        }))
}

/// Reports a collector that stopped answering once, and once more when it is back, however many batches fail in
/// between. (The SDK's own logging is compiled out: it would say so every five seconds.)
#[derive(Debug)]
struct Quiet<E> {
    inner: E,
    failing: AtomicBool,
}

impl<E> Quiet<E> {
    fn new(inner: E) -> Self {
        Self { inner, failing: AtomicBool::new(false) }
    }
}

impl<E: SpanExporter> SpanExporter for Quiet<E> {
    async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
        let result = self.inner.export(batch).await;
        match &result {
            Err(error) => {
                if !self.failing.swap(true, Ordering::Relaxed) {
                    tracing::warn!(%error, "traces aren't reaching the collector; dropping them until it answers");
                }
            }
            Ok(()) => {
                if self.failing.swap(false, Ordering::Relaxed) {
                    tracing::info!("traces are reaching the collector again");
                }
            }
        }
        result
    }

    fn shutdown_with_timeout(&self, timeout: Duration) -> OTelSdkResult {
        self.inner.shutdown_with_timeout(timeout)
    }

    fn force_flush(&self) -> OTelSdkResult {
        self.inner.force_flush()
    }

    fn set_resource(&mut self, resource: &Resource) {
        self.inner.set_resource(resource);
    }
}

struct Headers<'a>(&'a HeaderMap);

impl Extractor for Headers<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(|v| v.to_str().ok())
    }

    fn keys(&self) -> Vec<&str> {
        self.0.keys().map(|k| k.as_str()).collect()
    }
}

/// The 32-hex id of the trace `span` belongs to, once tracing is on. Starts the span: name and parent are final after.
fn trace_id(span: &Span) -> Option<String> {
    let id = span.context().span().span_context().trace_id();
    (id != TraceId::INVALID).then(|| id.to_string())
}

/// Name the request's span `METHOD route`, continue the caller's trace when it sent a W3C `traceparent`, and put the
/// trace id on the span (field `trace_id`, so every line logged inside carries it). Returns that id for the request's
/// own log line. The span must declare the fields `trace_id`, `otel.name` and `otel.kind` (empty). Does nothing, and
/// returns `None`, when tracing is off.
pub fn request_started(span: &Span, method: &str, route: &str, headers: &HeaderMap) -> Option<String> {
    if !enabled() {
        return None;
    }
    span.record("otel.name", format!("{method} {route}"));
    span.record("otel.kind", "server");
    span.set_attribute("http.request.method", method.to_string());
    span.set_attribute("http.route", route.to_string());
    let parent = TraceContextPropagator::new().extract(&Headers(headers));
    if parent.span().span_context().is_valid() {
        let _ = span.set_parent(parent);
    }
    let id = trace_id(span)?;
    span.record("trace_id", id.as_str());
    Some(id)
}

/// The answer's status (an error from 500 up) and who the access check found (one of its fixed outcomes; "" when it
/// didn't run).
pub fn request_finished(span: &Span, status: u16, who: &'static str) {
    if !enabled() {
        return;
    }
    span.set_attribute("http.response.status_code", i64::from(status));
    if !who.is_empty() {
        span.set_attribute("workbook.who", who);
    }
    if status >= 500 {
        failed(span);
    }
}

/// Mark a span as failed.
pub fn failed(span: &Span) {
    if enabled() {
        span.set_status(Status::error(""));
    }
}

/// A named step of answering a request (`access`, …): a child of whatever is running. No span when tracing is off.
pub fn step(name: &'static str) -> Span {
    if !enabled() {
        return Span::none();
    }
    tracing::info_span!("op", otel.name = name, otel.kind = "internal", trace_id = Empty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentelemetry::trace::{SpanId, SpanKind};
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::prelude::*;

    #[derive(Debug, Clone, Default)]
    struct Kept(Arc<Mutex<Vec<SpanData>>>);

    impl SpanExporter for Kept {
        async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
            self.0.lock().unwrap().extend(batch);
            Ok(())
        }
    }

    /// Run `work` with tracing on, and return the spans it finished.
    fn traced(work: impl FnOnce()) -> Vec<SpanData> {
        ENABLED.store(true, Ordering::Relaxed);
        let kept = Kept::default();
        let provider = SdkTracerProvider::builder().with_simple_exporter(kept.clone()).build();
        let subscriber = tracing_subscriber::registry().with(layer(&provider));
        tracing::subscriber::with_default(subscriber, work);
        let spans = kept.0.lock().unwrap().clone();
        spans
    }

    fn request_span() -> Span {
        tracing::info_span!("request", request_id = "5f0c", trace_id = Empty, otel.name = Empty, otel.kind = Empty)
    }

    fn attr(span: &SpanData, key: &str) -> Option<String> {
        span.attributes.iter().find(|kv| kv.key.as_str() == key).map(|kv| kv.value.to_string())
    }

    fn named<'a>(spans: &'a [SpanData], name: &str) -> &'a SpanData {
        spans.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no span named {name}"))
    }

    const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
    const CALLER: &str = "00f067aa0ba902b7";

    #[test]
    fn a_request_continues_the_callers_trace() {
        let mut headers = HeaderMap::new();
        headers.insert("traceparent", format!("00-{TRACE}-{CALLER}-01").parse().unwrap());
        let mut logged = None;
        let spans = traced(|| {
            let span = request_span();
            logged = request_started(&span, "GET", "/v1/vehicles/:year/:model", &headers);
            span.in_scope(|| {
                drop(step("access"));
                // A dependency's span and an ordinary log line stay out of the trace.
                drop(tracing::info_span!(target: "hyper", "connect", uri = "https://example.com/?token=1"));
                tracing::info!(email = "pat@example.com", "request");
                tracing::warn!(target: "sqlx::query", summary = "SELECT …", "slow statement");
            });
            request_finished(&span, 503, "owner");
        });
        assert_eq!(logged.as_deref(), Some(TRACE));
        assert_eq!(spans.len(), 2, "{spans:#?}");

        let request = named(&spans, "GET /v1/vehicles/:year/:model");
        assert_eq!(request.span_context.trace_id().to_string(), TRACE);
        assert_eq!(request.parent_span_id.to_string(), CALLER);
        assert_eq!(request.span_kind, SpanKind::Server);
        assert_eq!(attr(request, "http.request.method").as_deref(), Some("GET"));
        assert_eq!(attr(request, "http.route").as_deref(), Some("/v1/vehicles/:year/:model"));
        assert_eq!(attr(request, "http.response.status_code").as_deref(), Some("503"));
        assert_eq!(attr(request, "request_id").as_deref(), Some("5f0c"));
        assert_eq!(attr(request, "workbook.who").as_deref(), Some("owner"));
        assert!(matches!(request.status, Status::Error { .. }));
        assert_eq!(request.events.len(), 1, "only the slow statement");
        assert!(!format!("{request:?}").contains("pat@example.com"));

        let access = named(&spans, "access");
        assert_eq!(access.parent_span_id, request.span_context.span_id());
        assert_eq!(access.span_kind, SpanKind::Internal);
    }

    #[test]
    fn a_request_without_a_usable_traceparent_starts_a_trace() {
        for junk in [None, Some("garbage"), Some("00-0-0-01")] {
            let mut headers = HeaderMap::new();
            if let Some(junk) = junk {
                headers.insert("traceparent", junk.parse().unwrap());
            }
            let mut logged = None;
            let spans = traced(|| {
                let span = request_span();
                logged = request_started(&span, "POST", "/v1/client-events", &headers);
                request_finished(&span, 204, "");
            });
            let request = named(&spans, "POST /v1/client-events");
            assert_eq!(request.parent_span_id, SpanId::INVALID);
            assert!(matches!(request.status, Status::Unset));
            assert_eq!(attr(request, "workbook.who"), None);
            let id = logged.expect("a trace id");
            assert_eq!(id.len(), 32);
            assert!(id.chars().all(|c| c.is_ascii_hexdigit()) && id != "0".repeat(32));
            assert_eq!(request.span_context.trace_id().to_string(), id);
        }
    }

    #[tokio::test]
    async fn a_collector_that_fails_is_reported_once() {
        #[derive(Debug)]
        struct Down;
        impl SpanExporter for Down {
            async fn export(&self, _: Vec<SpanData>) -> OTelSdkResult {
                Err(opentelemetry_sdk::error::OTelSdkError::Timeout(Duration::from_secs(3)))
            }
        }
        let quiet = Quiet::new(Down);
        assert!(quiet.export(vec![]).await.is_err());
        assert!(quiet.failing.load(Ordering::Relaxed));
        assert!(quiet.export(vec![]).await.is_err());
    }

    #[test]
    fn sample_ratios() {
        assert_eq!(sample_ratio(None), 1.0);
        assert_eq!(sample_ratio(Some("0.25")), 0.25);
        assert_eq!(sample_ratio(Some(" 0 ")), 0.0);
        assert_eq!(sample_ratio(Some("7")), 1.0);
        assert_eq!(sample_ratio(Some("-1")), 0.0);
        assert_eq!(sample_ratio(Some("lots")), 1.0);
        assert_eq!(sample_ratio(Some("NaN")), 1.0);
    }
}
