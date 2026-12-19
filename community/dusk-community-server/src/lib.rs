//! Dusk Community's HTTP service: accounts, the board, live events over SSE, reporting and the
//! moderation dashboard. The router is built here and mounted by `main.rs` or by tests.
//!
//! The service stores no IP addresses. It binds loopback by default and expects TLS to be
//! terminated by a reverse proxy in front of it; see `docs/community.md`.

mod api;
mod events;
mod staff;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use dusk_community::model::*;
use dusk_community::store::{Store, StoreError, StoreResult, User};

/// Everything a request handler shares.
#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Store>,
    pub registrations: bool,
    pub bootstrap_admin: Option<String>,
    pub limiter: Arc<RateLimiter>,
    /// Currently open live-event streams, shown on the moderation dashboard.
    pub live: Arc<AtomicU32>,
}

/// Server settings, read from the environment in `main.rs`.
#[derive(Clone, Debug)]
pub struct Config {
    pub bind: String,
    pub data_dir: PathBuf,
    pub registrations: bool,
    pub bootstrap_admin: Option<String>,
    pub blocked_hashes: Vec<String>,
    pub rate_limits: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            bind: "127.0.0.1:8787".into(),
            data_dir: PathBuf::from("community-data"),
            registrations: true,
            bootstrap_admin: None,
            blocked_hashes: Vec::new(),
            rate_limits: true,
        }
    }
}

fn env_flag(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no" | "closed"
        ),
        Err(_) => default,
    }
}

impl Config {
    /// Reads `DUSK_COMMUNITY_*` variables. See `docs/community.md` for each one.
    pub fn from_env() -> Self {
        let mut config = Config::default();
        if let Ok(bind) = std::env::var("DUSK_COMMUNITY_BIND") {
            if !bind.trim().is_empty() {
                config.bind = bind.trim().to_string();
            }
        }
        if let Ok(data) = std::env::var("DUSK_COMMUNITY_DATA") {
            if !data.trim().is_empty() {
                config.data_dir = PathBuf::from(data.trim());
            }
        }
        config.registrations = env_flag("DUSK_COMMUNITY_REGISTRATIONS", true);
        config.rate_limits = env_flag("DUSK_COMMUNITY_RATE_LIMITS", true);
        config.bootstrap_admin = std::env::var("DUSK_COMMUNITY_BOOTSTRAP_ADMIN")
            .ok()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        config.blocked_hashes = std::env::var("DUSK_COMMUNITY_BLOCKED_HASHES")
            .unwrap_or_default()
            .split(',')
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
            .collect();
        config
    }
}

/// One line in a response-friendly error shape: `{"error": "..."}`.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn bad(message: impl Into<String>) -> Self {
        ApiError { status: StatusCode::BAD_REQUEST, message: message.into() }
    }
    pub fn unauthorized(message: impl Into<String>) -> Self {
        ApiError { status: StatusCode::UNAUTHORIZED, message: message.into() }
    }
    pub fn forbidden(message: impl Into<String>) -> Self {
        ApiError { status: StatusCode::FORBIDDEN, message: message.into() }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        ApiError { status: StatusCode::NOT_FOUND, message: message.into() }
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        ApiError { status: StatusCode::CONFLICT, message: message.into() }
    }
    pub fn internal() -> Self {
        ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: "Something went wrong on the server.".into(),
        }
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Invalid(m) => ApiError::bad(m),
            StoreError::Unauthorized(m) => ApiError::unauthorized(m),
            StoreError::Forbidden(m) => ApiError::forbidden(m),
            StoreError::NotFound(m) => ApiError::not_found(m),
            StoreError::Conflict(m) => ApiError::conflict(m),
            StoreError::RateLimited(m) => ApiError {
                status: StatusCode::TOO_MANY_REQUESTS,
                message: m,
            },
            StoreError::Internal(m) => {
                eprintln!("[dusk-community] internal error: {m}");
                ApiError::internal()
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(serde_json::json!({ "error": self.message }))).into_response()
    }
}

/// Extracts the bearer token from an `Authorization: Bearer ...` header.
pub fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ").or_else(|| value.strip_prefix("bearer "))?;
    let token = token.trim();
    if token.len() < 32 || token.len() > 128 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(token.to_string())
}

/// A handler extractor that requires a valid session. It always resolves to the account the
/// token belongs to, re-read from the database, so role or restriction changes apply at once.
pub struct AuthUser(pub User);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let token = bearer_token(&parts.headers)
            .ok_or_else(|| ApiError::unauthorized("Sign in to continue."))?;
        let user = state.store.user_for_token(&token)?;
        Ok(AuthUser(user))
    }
}

/// A handler extractor for routes that also work signed out. A missing or bad token is treated
/// as signed out; the launcher clears its saved session when `/v1/me` says 401.
pub struct MaybeUser(pub Option<User>);

impl FromRequestParts<AppState> for MaybeUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let Some(token) = bearer_token(&parts.headers) else {
            return Ok(MaybeUser(None));
        };
        match state.store.user_for_token(&token) {
            Ok(user) => Ok(MaybeUser(Some(user))),
            Err(StoreError::Unauthorized(_)) => Ok(MaybeUser(None)),
            Err(e) => Err(e.into()),
        }
    }
}

/// JSON body extractor that turns every parse or validation rejection into a 400 with a plain
/// `{"error": "..."}` body, matching the rest of the API.
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    Json<T>: FromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(ApiJson(value)),
            Err(rejection) => Err(ApiError::bad(rejection.body_text())),
        }
    }
}

/// Per-account, per-action rate limits. Keys are account ids (or usernames for sign-in
/// attempts), never IP addresses, and nothing is written to disk.
pub struct RateLimiter {
    inner: Mutex<HashMap<String, VecDeque<Instant>>>,
    enabled: bool,
}

/// bucket, maximum requests, window in seconds
const LIMITS: &[(&str, usize, u64)] = &[
    ("register", 60, 600),
    ("login", 12, 300),
    ("post", 10, 60),
    ("edit", 20, 60),
    ("comment", 30, 60),
    ("upload", 10, 300),
    ("report", 12, 600),
    ("appeal", 5, 3600),
    ("profile", 20, 300),
    ("reaction", 240, 60),
    ("search", 120, 60),
];

impl RateLimiter {
    pub fn new(enabled: bool) -> Self {
        RateLimiter { inner: Mutex::new(HashMap::new()), enabled }
    }

    pub fn default_limits() -> Self {
        RateLimiter::new(true)
    }

    /// Counts one request against `bucket` for `key`, or refuses with 429.
    pub fn check(&self, bucket: &str, key: &str) -> Result<(), ApiError> {
        if !self.enabled {
            return Ok(());
        }
        let Some(&(_, max, secs)) = LIMITS.iter().find(|(b, _, _)| *b == bucket) else {
            return Ok(());
        };
        let now = Instant::now();
        let window = Duration::from_secs(secs);
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 4096 {
            map.retain(|_, q| q.back().is_some_and(|t| now.duration_since(*t) < window));
        }
        let queue = map.entry(format!("{bucket}:{key}")).or_default();
        while queue.front().is_some_and(|t| now.duration_since(*t) >= window) {
            queue.pop_front();
        }
        if queue.len() >= max {
            return Err(ApiError {
                status: StatusCode::TOO_MANY_REQUESTS,
                message: "You are doing that too quickly. Wait a moment and try again.".into(),
            });
        }
        queue.push_back(now);
        Ok(())
    }
}

impl AppState {
    pub fn new(store: Arc<Store>, registrations: bool, bootstrap_admin: Option<String>, limiter: RateLimiter) -> Self {
        AppState {
            store,
            registrations,
            bootstrap_admin: bootstrap_admin.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()),
            limiter: Arc::new(limiter),
            live: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Builds server state from configuration, opening (and migrating) the store.
    pub fn from_config(config: &Config) -> StoreResult<Self> {
        let store = Store::open(&config.data_dir, config.blocked_hashes.clone())?;
        Ok(AppState::new(
            Arc::new(store),
            config.registrations,
            config.bootstrap_admin.clone(),
            RateLimiter::new(config.rate_limits),
        ))
    }
}

/// Grants the bootstrap administrator when no administrator exists yet and `name` is already
/// registered. Returns true when the role was granted.
pub fn maybe_bootstrap_admin(store: &Store, name: &str) -> StoreResult<bool> {
    if store.admin_count().unwrap_or(1) > 0 {
        return Ok(false);
    }
    match store.grant_role(name, Role::Administrator) {
        Ok(_) => Ok(true),
        Err(StoreError::NotFound(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Adds conservative security headers to every response.
async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

/// The full API, ready to serve. JSON bodies are capped at 64 KiB; uploads get their own
/// route with an 8 MiB cap (the image processor enforces the real limit).
pub fn router(state: AppState) -> Router {
    let api: Router<AppState> = Router::new()
        .route("/v1/health", get(api::health))
        .route("/v1/auth/register", post(api::register))
        .route("/v1/auth/login", post(api::login))
        .route("/v1/auth/logout", post(api::logout))
        .route("/v1/me", get(api::me).patch(api::update_me))
        .route("/v1/feed", get(api::feed))
        .route("/v1/posts", post(api::create_post))
        .route("/v1/posts/{id}", get(api::get_post).patch(api::edit_post).delete(api::delete_post))
        .route("/v1/posts/{id}/comments", get(api::comments).post(api::create_comment))
        .route("/v1/comments/{id}", delete(api::delete_comment).patch(api::edit_comment))
        .route("/v1/reactions", post(api::react))
        .route("/v1/attachments/{id}", get(api::attachment))
        .route("/v1/users/{username}", get(api::profile))
        .route("/v1/users/{id}/block", post(api::block).delete(api::unblock))
        .route("/v1/users/{id}/mute", post(api::mute).delete(api::unmute))
        .route("/v1/reports", post(api::file_report))
        .route("/v1/reports/mine", get(api::my_reports))
        .route("/v1/notifications", get(api::notifications))
        .route("/v1/notifications/read", post(api::notifications_read))
        .route("/v1/actions/mine", get(api::my_actions))
        .route("/v1/appeals", post(api::file_appeal))
        .route("/v1/appeals/mine", get(api::my_appeals))
        .route("/v1/events", get(events::events))
        .route("/v1/mod/overview", get(staff::overview))
        .route("/v1/mod/queue", get(staff::queue))
        .route("/v1/mod/queue/{kind}/{id}/decide", post(staff::decide_queue))
        .route("/v1/mod/reports", get(staff::reports))
        .route("/v1/mod/reports/{id}/claim", post(staff::claim_report))
        .route("/v1/mod/reports/{id}/resolve", post(staff::resolve_report))
        .route("/v1/mod/users", get(staff::users))
        .route("/v1/mod/users/{id}/action", post(staff::user_action))
        .route("/v1/mod/actions/{id}/reverse", post(staff::reverse_action))
        .route("/v1/mod/appeals", get(staff::appeals))
        .route("/v1/mod/appeals/{id}/claim", post(staff::claim_appeal))
        .route("/v1/mod/appeals/{id}/decide", post(staff::decide_appeal))
        .route("/v1/mod/audit", get(staff::audit))
        .route("/v1/mod/audit/verify", get(staff::verify_audit))
        .route("/v1/mod/evidence", get(staff::evidence_list))
        .route("/v1/mod/evidence/{id}", get(staff::evidence_get))
        .route("/v1/admin/roles", post(staff::set_role))
        .layer(DefaultBodyLimit::max(64 * 1024));

    let uploads: Router<AppState> = Router::new()
        .route("/v1/uploads", post(api::upload))
        .layer(DefaultBodyLimit::max(
            dusk_community::upload::MAX_UPLOAD_BYTES + 1024,
        ));

    api.merge(uploads)
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}
