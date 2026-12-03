use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    http::StatusCode,
    Json,
    Router, routing::delete, routing::get, routing::post,
};
use axum::extract::{DefaultBodyLimit, MatchedPath, Request};
use axum::http::Method;
use axum::middleware::{self, Next};
use crate::access::{self, Access, Caller};
use crate::{client_events, limits, metrics, telemetry};
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue};
use axum::response::{Html, IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mime_sniffer::MimeTypeSniffer;
use serde_derive::{Deserialize, Serialize};
use struct_convert::Convert;
use tower::ServiceBuilder;
use tower_http::compression::CompressionLayer;
use tower_http::cors::CorsLayer;
use tracing::error;
use crate::content_store::ContentStore;
use crate::models::{Document, TreeNode, TreeNodePath, Vehicle};
use crate::settings::Settings;

#[derive(clap::Args)]
#[command(version, about, long_about = None)]
pub struct ApiArgs {}

pub struct Api {
    content_store: ContentStore,
    settings: Settings,
    access: Access,
}

impl Api {
    pub fn new(settings: &Settings, _args: &ApiArgs) -> Self {
        let content_store = ContentStore::serving(&settings);

        Api {
            settings: settings.clone(),
            access: Access::new(&settings.access),
            content_store,
        }
    }
}

// Make our own error that wraps `anyhow::Error`.
struct AppError(anyhow::Error);

// Tell axum how to convert `AppError` into a response.
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = if self.0.downcast_ref::<crate::content_store::Error>()
            .map(|e| e.is_not_found())
            .unwrap_or(false)
        {
            StatusCode::NOT_FOUND
        } else {
            error!("{:?}", self.0);
            StatusCode::INTERNAL_SERVER_ERROR
        };
        (status, format!("{}", self.0)).into_response()
    }
}

// This enables using `?` on functions that return `Result<_, anyhow::Error>` to turn them into
// `Result<_, AppError>`. That way you don't need to do that manually.
impl<E> From<E> for AppError
where
    E: Into<anyhow::Error>,
{
    fn from(err: E) -> Self {
        Self(err.into())
    }
}

/// Logs as JSON lines (what the log pipeline parses) unless a person is reading them in a terminal. `RUST_LOG`
/// sets the level; `info` when unset. Starts traces too when `WORKBOOK_OTLP_ENDPOINT` is set: keep what comes back
/// until the end, to send the last spans.
fn init_logging() -> Option<telemetry::Telemetry> {
    use std::io::IsTerminal;
    use tracing_subscriber::prelude::*;
    let telemetry = telemetry::start();
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let registry = tracing_subscriber::registry().with(filter).with(telemetry.as_ref().map(|t| t.layer()));
    if std::io::stdout().is_terminal() {
        registry.with(tracing_subscriber::fmt::layer()).init();
    } else {
        registry.with(tracing_subscriber::fmt::layer().json()).init();
    }
    telemetry
}

/// Resolves when the pod is told to stop (SIGTERM) or a person presses Ctrl-C.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

pub const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Who the access check found, left on the response for the request's log line. One of a fixed list.
#[derive(Clone, Copy)]
struct Who(&'static str);

/// The outermost layer: gives every request an id (the caller's own when it sent a UUID), times it, counts it and
/// writes its log line. The id comes back in `X-Request-Id` and is on every line logged while answering.
async fn observe(request: Request, next: Next) -> Response {
    use tracing::Instrument;
    let id = request.headers().get(&REQUEST_ID)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| uuid::Uuid::parse_str(v.trim()).ok())
        .unwrap_or_else(uuid::Uuid::new_v4);
    let id_header = HeaderValue::from_str(&id.to_string()).expect("a UUID is a valid header value");
    let mut path = request.uri().path().to_string();
    if path == "/healthz" {
        let mut response = next.run(request).await;
        response.headers_mut().insert(REQUEST_ID, id_header);
        return response;
    }
    let method = request.method().clone();
    let route = metrics::route_label(request.extensions().get::<MatchedPath>().map(|m| m.as_str()));
    // The one path that carries an address (DELETE /v1/invitations/:email) is logged as its template.
    if route.contains(":email") {
        path = route.clone();
    }
    // The signed-in address, as the gate forwarded it ("" when it didn't).
    let email = request.headers().get(access::EMAIL_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(access::normalize)
        .unwrap_or_default();
    let agent = request.headers().get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|a| a.chars().take(60).collect::<String>())
        .unwrap_or_default();
    let started = std::time::Instant::now();
    let in_flight = metrics::in_flight();
    // Every line logged while answering carries the id (and, with tracing on, the trace's).
    let span = tracing::info_span!("request", request_id = %id, trace_id = tracing::field::Empty,
        otel.name = tracing::field::Empty, otel.kind = tracing::field::Empty);
    let trace_id = telemetry::request_started(&span, method.as_str(), &route, request.headers()).unwrap_or_default();
    let mut response = next.run(request).instrument(span.clone()).await;
    drop(in_flight);
    let took = started.elapsed();
    response.headers_mut().insert(REQUEST_ID, id_header);
    let status = response.status().as_u16();
    metrics::http_request(&method, &route, status, took);
    let who = response.extensions().get::<Who>().map(|w| w.0).unwrap_or("");
    telemetry::request_finished(&span, status, who);
    tracing::info!(method = %method, path = %path, route = %route, status, ms = took.as_millis() as u64,
        who, email = %email, request_id = %id, trace_id = %trace_id, agent = %agent, "request");
    response
}

pub async fn serve(bind_address: &String, api: Api) -> Result<(), anyhow::Error> {
    let telemetry = init_logging();
    metrics::spawn_listener().await;
    tokio::spawn(metrics::sample_pool(api.content_store.pool().clone()));
    tokio::spawn(metrics::product_loop(api.content_store.pool().clone()));
    tracing::info!(version = metrics::version(), "workbook api starting");

    let shared_state = Arc::new(api);

    let vehicles_routes = Router::new()
        .route("/", get(get_vehicles))
        .route("/:year/:model", get(get_vehicle))
        .route("/:year/:model/illustrations", get(get_vehicle_illustration))
        .route("/:year/:model/documents/search", get(search_documents_by_vehicle));

    let vehicle_component_tree_routes = Router::new()
        .route("/:year/:model", get(root_tree_node))
        .route("/:year/:model/", get(root_tree_node))
        .route("/:year/:model/documents", get(get_vehicle_documents))
        .route("/nodes/:node_id", get(get_tree_node))
        .route("/nodes/:node_id/ancestors", get(get_ancestors))
        .route("/nodes/:node_id/documents", get(get_documents))
        .route("/nodes/:node_id/documents/search", get(search_documents_in_subtree))
        .route("/illustrations/:illustration_id", get(get_illustration));

    // need to add:
    // workshop lit

    // media image
    let workshop_literature_routes = Router::new()
        .route("/search", post(search_documents))
        .route("/:hkap_id", get(get_document));

    let content_routes = Router::new()
        .route("/workshop_image/:image_id/:size", get(get_workshop_image))
        .route("/media/:media_id", get(get_media))
        .route("/tool_data/:year/:model/:tool_id", get(get_tool_data))
        .route("/tool_image/:image_id", get(get_tool_image))
        .route("/translations", get(get_translations));

    // Everything that serves content, for people who are let in (see `access.rs`).
    let guarded = Router::new()
        .nest("/v1/vehicles", vehicles_routes)
        .nest("/v1/vehicle_component_tree", vehicle_component_tree_routes)
        .nest("/v1/workshop_literature", workshop_literature_routes)
        .nest("/v1/content", content_routes)
        .route("/v1/invitations", get(list_invitations).post(create_invitation))
        .route("/v1/invitations/:email", delete(delete_invitation))
        .layer(middleware::from_fn_with_state(shared_state.clone(), guard));

    // Open to anyone the sign-in gate lets through, so a person who isn't invited can be told so.
    let app = Router::new()
        .route("/v1/app/session", get(app_session))
        .route("/v1/me", get(me))
        .route("/v1/client-events", post(client_events::report).layer(DefaultBodyLimit::max(client_events::MAX_BODY_BYTES)))
        // For the pod's probes; no Ingress routes it (only /v1 is public).
        .route("/healthz", get(|| async { "ok" }))
        .merge(guarded)
        // No route takes more than a small JSON body (`limits.rs`).
        .layer(DefaultBodyLimit::max(limits::MAX_BODY_BYTES))
        .layer(ServiceBuilder::new().layer(CompressionLayer::new()))
        // Per-caller rate limits, then (outside them) the cap on requests answered at once.
        .layer(middleware::from_fn(limits::check))
        .layer(middleware::from_fn(limits::admit))
        .layer(CorsLayer::permissive().expose_headers([REQUEST_ID]))
        .layer(middleware::from_fn(observe))
        .with_state(shared_state);

    let listener = tokio::net::TcpListener::bind(&bind_address).await.unwrap();
    // On SIGTERM, finish what is being answered, then send the last spans.
    axum::serve(listener, app).with_graceful_shutdown(stop_signal()).await?;
    if let Some(telemetry) = telemetry {
        telemetry.shutdown().await;
    }
    Ok(())
}

#[derive(Default, Debug, Serialize, Deserialize, Clone)]
struct DocumentsResponse {
    pub hkap_id: String,
    pub variant_id: String,
    pub language_code: String,
    pub version: i32,
    pub vehicle_component: String,
    pub title: String,
    pub document_type: String,
    pub publication_date: String,
    pub file_format: String,
    pub vehicle_component_with_document_index: String,
    pub new: bool,
    pub bookmarked: bool,
}

impl From<&Document> for DocumentsResponse {
    fn from(item: &Document) -> Self {
        DocumentsResponse {
            hkap_id: item.hkap_id.clone(),
            variant_id: item.variant_id.clone(),
            language_code: item.language_code.clone(),
            version: item.version,
            vehicle_component: item.vehicle_component.clone(),
            title: item.title.clone(),
            document_type: item.document_type.clone(),
            publication_date: item.publication_date.clone(),
            file_format: item.file_format.clone(),
            vehicle_component_with_document_index: item.vehicle_component_with_document_index.clone(),
            new: item.new,
            bookmarked: item.bookmarked,
        }
    }
}

#[derive(Default, Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SearchDocumentsRequest {
    pub vehicle: String,
    pub year: i32,
    pub apos_number: String,
    pub document_type: String,
}

#[derive(Default, Debug, Serialize, Deserialize, Clone)]
struct TreeNodeResponse {
    node_id: i32,
    vehicle: String,
    year: i32,
    node_value: String,
    name: Option<String>,
    illustration_id: i32,
    location: Option<String>,
    filter_applies: Option<bool>,
    is_folder: bool,
    total_children: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_node_id: Option<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<TreeNodeResponse>,
}

impl From<&TreeNode> for TreeNodeResponse {
    fn from(item: &TreeNode) -> Self {
        TreeNodeResponse {
            node_id: item.node_id,
            vehicle: item.vehicle.clone().unwrap(),
            year: item.year.unwrap(),
            node_value: item.node_value.clone(),
            name: item.name.clone(),
            illustration_id: item.illustration_id,
            location: item.location.clone(),
            filter_applies: item.filter_applies,
            is_folder: false,
            total_children: 0,
            parent_node_id: None,
            children: vec![],
        }
    }
}

impl From<TreeNode> for TreeNodeResponse {
    fn from(item: TreeNode) -> Self {
        TreeNodeResponse {
            node_id: item.node_id,
            vehicle: item.vehicle.clone().unwrap(),
            year: item.year.unwrap(),
            node_value: item.node_value.clone(),
            name: item.name.clone(),
            illustration_id: item.illustration_id,
            location: item.location.clone(),
            filter_applies: item.filter_applies,
            is_folder: false,
            total_children: 0,
            parent_node_id: None,
            children: vec![],
        }
    }
}

#[derive(Default, Debug, Serialize, Deserialize, Clone)]
struct VehicleResponse {
    year: i32,
    vehicle: String,
    name: String,
    image_url: String,
}

impl From<Vehicle> for VehicleResponse {
    fn from(item: Vehicle) -> Self {
        VehicleResponse {
            vehicle: item.vehicle.clone(),
            year: item.year,
            name: item.name.clone(),
            image_url: "".to_string(),
        }
    }
}

#[derive(Default, Debug, Serialize, Deserialize, Clone)]
struct ToolDataResponse {
    pub title: String,
    pub tool_number_pag: String,
    pub tool_number_vw: Option<String>,
    pub tool_type: String,
    pub dealer_classification: String,
    pub description: String,
    pub hook_code: Option<String>,
    pub model_series: Option<String>,
    pub order_type: Option<String>,
    pub tool_order_number: Option<String>,
    pub state: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub distributors: Vec<crate::models::ToolDistributor>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub referencing_documents: Vec<ReferencingDocument>,
}

#[derive(Default, Debug, Serialize, Deserialize, Clone, Convert)]
#[convert(from = "crate::models::Document")]
pub struct ReferencingDocument {
    pub hkap_id: String,
    pub variant_id: String,
    pub language_code: String,
    pub version: i32,
    pub vehicle_component: String,
    pub title: String,
    pub document_type: String,
    pub publication_date: String,
    pub file_format: String,
    pub vehicle_component_with_document_index: String,
    pub new: bool,
    pub bookmarked: bool,
}

impl From<crate::models::Tool> for ToolDataResponse {
    fn from(item: crate::models::Tool) -> Self {
        ToolDataResponse {
            title: item.title.clone(),
            tool_number_pag: item.tool_number_pag.clone(),
            tool_number_vw: item.tool_number_vw.clone(),
            tool_type: item.tool_type.clone(),
            dealer_classification: item.dealer_classification.clone(),
            description: item.description.clone(),
            hook_code: item.hook_code.clone(),
            model_series: item.model_series.clone(),
            order_type: item.order_type.clone(),
            tool_order_number: item.tool_order_number.clone(),
            state: item.state.clone(),
            distributors: vec![],
            referencing_documents: vec![],
        }
    }
}

async fn get_vehicles(State(state): State<Arc<Api>>) -> Result<Json<Vec<VehicleResponse>>, AppError> {
    let vehicles = state.content_store.get_vehicles()?.into_iter().map(|vehicle| {
        let mut new: VehicleResponse = vehicle.into();
        new.image_url = format!("{}/v1/vehicles/{}/{}/illustrations", state.settings.api.host, new.year, &new.vehicle);
        new
    }).collect();
    Ok(Json(vehicles))
}

async fn get_vehicle(State(state): State<Arc<Api>>, Path((year, vehicle)): Path<(i32, String)>) -> Result<Json<VehicleResponse>, AppError> {
    let vehicle = state.content_store.get_vehicle(year, &vehicle)?;
    let mut new: VehicleResponse = vehicle.into();
    new.image_url = format!("{}/v1/vehicles/{}/{}/illustrations", state.settings.api.host, new.year, &new.vehicle);
    Ok(Json(new))
}

async fn get_vehicle_illustration(State(state): State<Arc<Api>>, Path((year, vehicle)): Path<(i32, String)>) -> impl IntoResponse {
    let illustration = match state.content_store.get_vehicle_illustration(year, &vehicle) {
        Ok(ill) => ill,
        Err(e) => return Err((StatusCode::BAD_REQUEST, e.to_string()))
    };

    let content_type = match mime_guess::from_ext("png").first_raw() {
        Some(mime) => mime,
        None => return Err((StatusCode::BAD_REQUEST, "MIME Type couldn't be determined".to_string()))
    };

    let headers = [
        (header::CONTENT_TYPE, content_type),
    ];

    let body = Body::from(illustration);
    Ok((headers, body))
}

fn get_children_nodes(state: Arc<Api>, node_id: i32) -> Result<Vec<TreeNodeResponse>, AppError> {
    let children: Vec<TreeNodeResponse> = state.content_store.get_children_nodes(node_id)?.iter().filter_map(|c| {
        let mut r: TreeNodeResponse = c.into();
        if let Ok(links) = state.content_store.get_links(r.node_id) {
            r.is_folder = links.len() > 0;
            r.total_children = links.len();
        }
        // Skip nodes with no documents anywhere in their subtree
        match state.content_store.subtree_has_documents(r.node_id) {
            Ok(true) => Some(r),
            _ => None,
        }
    }).collect();
    Ok(children)
}

async fn get_translations(State(state): State<Arc<Api>>) -> Result<Json<HashMap<String, String>>, AppError> {
    let translations = state.content_store.get_translations()?;
    Ok(Json(translations))
}


async fn root_tree_node(State(state): State<Arc<Api>>, Path((year, vehicle)): Path<(i32, String)>) -> Result<Json<TreeNodeResponse>, AppError> {
    let node = state.content_store.get_tree_node(&vehicle, year, None)?;
    let children = get_children_nodes(state, node.node_id)?;
    let mut response: TreeNodeResponse = node.into();
    response.is_folder = children.len() > 0;
    response.total_children = children.len();
    response.children = children;
    Ok(Json(response))
}

async fn get_tree_node(State(state): State<Arc<Api>>, Path(node_id): Path<i32>) -> Result<Json<TreeNodeResponse>, AppError> {
    let node = state.content_store.get_tree_node_by_id(node_id)?;

    let mut result: TreeNodeResponse = node.clone().into();

    if let Ok(parent_id) = state.content_store.get_parent(node.node_id) {
        result.parent_node_id = Some(parent_id);
    }

    result.children = get_children_nodes(state, node.node_id)?;
    result.is_folder = result.children.len() > 0;
    result.total_children = result.children.len();
    Ok(Json(result))
}


/// Serves the request only for someone who is let in.
async fn guard(State(state): State<Arc<Api>>, request: Request, next: Next) -> Response {
    // A CORS preflight carries no credentials and reveals nothing.
    if request.method() == Method::OPTIONS {
        return next.run(request).await;
    }
    let caller = telemetry::step("access").in_scope(|| state.access.caller(request.headers(), &state.content_store));
    let who = match &caller {
        Ok(Caller::Open) => "open",
        Ok(Caller::Owner(_)) => "owner",
        Ok(Caller::Invited(_)) => "invited",
        Ok(Caller::Stranger(_)) => "stranger",
        Ok(Caller::Locked) => "locked",
        Ok(Caller::Unknown) => "unknown",
        Err(_) => "error",
    };
    metrics::access(who);
    let mut response = match caller {
        Ok(caller) if caller.allowed() => next.run(request).await,
        Ok(Caller::Stranger(email)) => (StatusCode::FORBIDDEN, not_invited(&email)).into_response(),
        Ok(Caller::Locked) => (StatusCode::FORBIDDEN, LOCKED).into_response(),
        Ok(_) => (StatusCode::UNAUTHORIZED, "Sign in to use Workbook.").into_response(),
        Err(err) => AppError(err).into_response(),
    };
    response.extensions_mut().insert(Who(who));
    response
}

const LOCKED: &str = "This Workbook has no owner set up on the server, so nobody can get in. Its administrator needs to fix the server's configuration.";

fn not_invited(email: &str) -> String {
    format!("This Workbook is invite-only. Ask its owner to invite {email}. \
             If you signed in with Apple and chose Hide My Email, that private address is the one to invite.")
}

#[derive(Serialize)]
struct MeResponse {
    /// The signed-in address; null when access isn't managed by the API.
    email: Option<String>,
    /// May see the manuals.
    allowed: bool,
    /// May invite people and take their access away.
    owner: bool,
    /// True when the API keeps the list of who gets in.
    invite_only: bool,
    /// What to tell someone who isn't allowed.
    message: Option<String>,
}

async fn me(State(state): State<Arc<Api>>, headers: HeaderMap) -> Result<Response, AppError> {
    let caller = state.access.caller(&headers, &state.content_store)?;
    if caller == Caller::Unknown {
        return Ok((StatusCode::UNAUTHORIZED, "Sign in to use Workbook.").into_response());
    }
    let message = match &caller {
        Caller::Stranger(email) => Some(not_invited(email)),
        Caller::Locked => Some(LOCKED.to_string()),
        _ => None,
    };
    Ok(Json(MeResponse {
        email: caller.email().map(str::to_string),
        allowed: caller.allowed(),
        owner: caller.is_owner(),
        invite_only: state.access.managed(),
        message,
    }).into_response())
}

#[derive(Serialize)]
struct PeopleResponse {
    /// Always have access; set in the server's configuration.
    owners: Vec<String>,
    invitations: Vec<crate::content_store::Invitation>,
}

#[derive(Deserialize)]
struct InvitationInput {
    email: String,
    /// A word on who this is, for the list.
    note: Option<String>,
}

/// The owner making this request, or the refusal to send instead.
fn owner(state: &Api, headers: &HeaderMap) -> Result<String, Response> {
    match state.access.caller(headers, &state.content_store) {
        Ok(Caller::Owner(email)) => Ok(email),
        Ok(_) => Err((StatusCode::FORBIDDEN, "Only an owner of this Workbook can manage who has access.").into_response()),
        Err(err) => Err(AppError(err).into_response()),
    }
}

async fn list_invitations(State(state): State<Arc<Api>>, headers: HeaderMap) -> Result<Response, AppError> {
    if let Err(refusal) = owner(&state, &headers) {
        return Ok(refusal);
    }
    Ok(Json(PeopleResponse {
        owners: state.settings.access.owners.iter().filter_map(|e| access::normalize(e)).collect(),
        invitations: state.content_store.list_invitations()?,
    }).into_response())
}

/// The most people who can be invited at once.
const MAX_INVITATIONS: i64 = 500;
/// A note is cut to this many characters.
const MAX_NOTE: usize = 200;
/// The longest text search taken.
const MAX_SEARCH_CHARS: usize = 100;

/// A search too long to be a person's is refused before it reaches the database.
fn check_search(q: &str) -> Result<(), Response> {
    if q.chars().count() > MAX_SEARCH_CHARS {
        return Err((StatusCode::BAD_REQUEST, format!("Search for {MAX_SEARCH_CHARS} characters or fewer.")).into_response());
    }
    Ok(())
}

/// Invites an address: it is let in from its next request. Inviting it again changes nothing.
async fn create_invitation(State(state): State<Arc<Api>>, headers: HeaderMap, Json(input): Json<InvitationInput>) -> Result<Response, AppError> {
    let by = match owner(&state, &headers) {
        Ok(email) => email,
        Err(refusal) => return Ok(refusal),
    };
    let Some(email) = access::normalize(&input.email) else {
        return Ok((StatusCode::BAD_REQUEST, "That doesn't look like an email address.").into_response());
    };
    if state.access.is_owner(&email) {
        return Ok((StatusCode::BAD_REQUEST, "That address is an owner and already has access.").into_response());
    }
    let note = input.note.map(|n| n.trim().chars().take(MAX_NOTE).collect::<String>()).filter(|n| !n.is_empty());
    // Inviting someone again only updates them, so the cap is on new addresses.
    if state.content_store.get_invitation(&email)?.is_none() && state.content_store.count_invitations()? >= MAX_INVITATIONS {
        return Ok((StatusCode::CONFLICT, "The invitation list is full. Remove someone first.").into_response());
    }
    state.content_store.add_invitation(&email, note.as_deref(), Some(&by))?;
    state.access.forget(&email);
    let invitation = state.content_store.get_invitation(&email)?;
    Ok((StatusCode::CREATED, Json(invitation)).into_response())
}

/// Takes someone's access away, from their next request.
async fn delete_invitation(State(state): State<Arc<Api>>, headers: HeaderMap, Path(email): Path<String>) -> Result<Response, AppError> {
    if let Err(refusal) = owner(&state, &headers) {
        return Ok(refusal);
    }
    let Some(email) = access::normalize(&email) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let removed = state.content_store.remove_invitation(&email)?;
    state.access.forget(&email);
    Ok(if removed { StatusCode::NO_CONTENT } else { StatusCode::NOT_FOUND }.into_response())
}

/// Hands the caller's login-gate session to the native app.
///
/// The app signs in through the gate in the system sign-in sheet
/// (ASWebAuthenticationSession), which is the only place passkeys / the Sign in with
/// Apple sheet work — but that sheet's cookies live in Safari's jar, not the app's. The
/// sheet finishes by loading this endpoint, which is behind the gate like everything
/// else: reaching it at all means the request carries a valid session. It redirects to
/// the app's callback URL with the request's cookies, and the app installs them for its
/// own requests.
///
/// The redirect target is fixed (never taken from the request), so this can't be used to
/// send a session anywhere but the `workbook:` scheme.
async fn app_session(headers: HeaderMap) -> Response {
    let cookies = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("; ");
    let encoded = percent_encoding::utf8_percent_encode(&cookies, percent_encoding::NON_ALPHANUMERIC);
    Response::builder()
        .status(StatusCode::FOUND)
        .header(header::LOCATION, format!("workbook://session?cookies={encoded}"))
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::empty())
        .unwrap()
}

async fn get_illustration(State(state): State<Arc<Api>>, Path(illustration_id): Path<i32>) -> Result<Html<String>, AppError> {
    let content = state.content_store.get_illustration(illustration_id)?;
    Ok(Html(content))
}

async fn get_tool_data(State(state): State<Arc<Api>>, Path((year, vehicle, tool_id)): Path<(i32, String, String)>) -> Result<Json<ToolDataResponse>, AppError> {
    // The tool id arrives base64-encoded in the URL. Return an error on malformed
    // input rather than panicking (which would crash the worker thread).
    let decoded = STANDARD.decode(tool_id.as_bytes())
        .map_err(|e| anyhow::anyhow!("invalid tool id encoding: {e}"))?;
    let tool_id = &String::from_utf8(decoded)
        .map_err(|e| anyhow::anyhow!("invalid tool id: {e}"))?;
    let tool = state.content_store.get_tool_data(tool_id)?;
    let mut result: ToolDataResponse = tool.clone().into();
    let id = tool.id.ok_or_else(|| anyhow::anyhow!("tool {tool_id} has no id"))?;
    result.distributors = state.content_store.get_tool_distributors(id)?.into();
    result.referencing_documents = state.content_store.get_referencing_documents(year, vehicle, id)?.iter().map(|d| d.clone().into()).collect();
    Ok(Json(result))
}

async fn get_tool_image(State(state): State<Arc<Api>>, Path(image_id): Path<String>) -> Response {
    // The id arrives base64-encoded. Anything else is a bad request, not a panic.
    let Some(image_id) = STANDARD.decode(image_id.as_bytes()).ok().and_then(|d| String::from_utf8(d).ok()) else {
        return (StatusCode::BAD_REQUEST, "invalid tool image id").into_response();
    };
    let content = match state.content_store.get_tool_image(&image_id) {
        Ok(x) => x,
        Err(e) => return (StatusCode::NOT_FOUND, format!("Tool image not found: {}", e).to_string()).into_response()
    };

    let content_type = content.sniff_mime_type().unwrap_or_else(|| "image/svg+xml");

    (StatusCode::OK, [("content-type", content_type)], content.clone()).into_response()
}

async fn get_media(State(state): State<Arc<Api>>, Path(media_id): Path<String>) -> Response {
    let content = match state.content_store.get_media(&media_id) {
        Ok(x) => x,
        Err(e) => return (StatusCode::NOT_FOUND, format!("Media id not found: {}", e).to_string()).into_response()
    };

    let content_type = content.sniff_mime_type().unwrap_or_else(|| "image/svg+xml");

    (StatusCode::OK, [("content-type", content_type)], content.clone()).into_response()
}

async fn get_workshop_image(State(state): State<Arc<Api>>, Path((image_id, size)): Path<(i32, String)>) -> Response {
    let content = match state.content_store.get_workshop_image(image_id, &size) {
        Ok(x) => x,
        Err(e) => return (StatusCode::NOT_FOUND, format!("Workshop image not found: {}", e).to_string()).into_response()
    };

    let content_type = content.sniff_mime_type().unwrap_or_else(|| "image/svg+xml");

    (StatusCode::OK, [("content-type", content_type)], content.clone()).into_response()
}

async fn get_document(State(state): State<Arc<Api>>, Path(hkap_id): Path<String>) -> Result<String, AppError> {
    let result = state.content_store.get_document(&hkap_id)?;
    let s = jsonxf::pretty_print(String::from_utf8(result.content.clone())?.as_str()).unwrap();
    Ok(s.into())
}

async fn search_documents(State(state): State<Arc<Api>>, body: Json<SearchDocumentsRequest>) -> Result<Json<Vec<DocumentsResponse>>, AppError> {
    let result = state.content_store.search_documents(&body.vehicle, body.year, &body.document_type, &body.apos_number)?;
    Ok(Json(result.iter().map(|d| d.into()).collect::<Vec<DocumentsResponse>>()))
}

async fn get_documents(State(state): State<Arc<Api>>, Path(node_id): Path<i32>) -> Result<Json<Vec<DocumentsResponse>>, AppError> {
    let result = state.content_store.list_documents_by_node_id(node_id)?.iter().map(|d| d.into()).collect::<Vec<DocumentsResponse>>();
    Ok(Json(result))
}

// Every document for a vehicle (its whole tree), so the list can show data the
// moment a vehicle is picked, before drilling into a component. Filters by
// (vehicle, year) directly rather than recursively expanding the tree from the root.
async fn get_vehicle_documents(State(state): State<Arc<Api>>, Path((year, vehicle)): Path<(i32, String)>) -> Result<Json<Vec<DocumentsResponse>>, AppError> {
    let result = state.content_store.list_vehicle_documents(&vehicle, year)?.iter().map(|d| d.into()).collect::<Vec<DocumentsResponse>>();
    Ok(Json(result))
}

// Ancestor path (root -> current) for a node, for the sidebar breadcrumb.
async fn get_ancestors(State(state): State<Arc<Api>>, Path(node_id): Path<i32>) -> Result<Json<Vec<TreeNodePath>>, AppError> {
    Ok(Json(state.content_store.get_ancestors(node_id)?))
}

#[derive(Debug, Deserialize)]
struct SubtreeSearchQuery {
    q: String,
}

async fn search_documents_in_subtree(
    State(state): State<Arc<Api>>,
    Path(node_id): Path<i32>,
    Query(params): Query<SubtreeSearchQuery>,
) -> Result<Response, AppError> {
    if let Err(refusal) = check_search(&params.q) {
        return Ok(refusal);
    }
    let result = state
        .content_store
        .search_documents_in_subtree(node_id, &params.q)?
        .iter()
        .map(|d| d.into())
        .collect::<Vec<DocumentsResponse>>();
    Ok(Json(result).into_response())
}

async fn search_documents_by_vehicle(
    State(state): State<Arc<Api>>,
    Path((year, vehicle)): Path<(i32, String)>,
    Query(params): Query<SubtreeSearchQuery>,
) -> Result<Response, AppError> {
    if let Err(refusal) = check_search(&params.q) {
        return Ok(refusal);
    }
    let result = state
        .content_store
        .search_documents_by_vehicle(&vehicle, year, &params.q)?
        .iter()
        .map(|d| d.into())
        .collect::<Vec<DocumentsResponse>>();
    Ok(Json(result).into_response())
}
