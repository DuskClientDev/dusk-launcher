//! Staff and administrator endpoints under `/v1/mod/...` and `/v1/admin/...`.
//!
//! Every handler passes the signed-in account to the store, which re-checks staff or
//! administrator permissions on every call. Signed-out callers get 401; ordinary members get
//! 403. Data is filtered before it leaves the server: moderators never see evidence snapshots,
//! account details beyond moderation needs, or anyone's private session data.

use axum::extract::{Path, Query, State};
use axum::Json;
use dusk_community::model::*;
use serde::Deserialize;

use crate::{ApiError, ApiJson, AppState, AuthUser};

#[derive(Deserialize, Default)]
pub struct BoolQuery {
    pub all: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

fn flag(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// `GET /v1/mod/overview`
pub async fn overview(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<ModOverview>, ApiError> {
    let mut overview = state.store.mod_overview(&user)?;
    overview.live_connections = state
        .live
        .load(std::sync::atomic::Ordering::SeqCst);
    overview.health = state.store.health(state.registrations);
    Ok(Json(overview))
}

/// `GET /v1/mod/queue`
pub async fn queue(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<Vec<QueueItem>>, ApiError> {
    Ok(Json(state.store.mod_queue(&user)?))
}

#[derive(Deserialize)]
pub struct DecideRequest {
    pub action: String,
    #[serde(default)]
    pub reason: String,
}

/// `POST /v1/mod/queue/{kind}/{id}/decide`
pub async fn decide_queue(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((kind, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<DecideRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let kind = match kind.as_str() {
        "post" => TargetKind::Post,
        "comment" => TargetKind::Comment,
        _ => return Err(ApiError::bad("Queue items are posts or comments.")),
    };
    state
        .store
        .decide_queue_item(&user, kind, &id, &body.action, &body.reason)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `GET /v1/mod/reports?all=1`
pub async fn reports(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Query(query): Query<BoolQuery>,
) -> Result<Json<Vec<ModReport>>, ApiError> {
    Ok(Json(
        state.store.mod_reports(&user, flag(query.all.as_deref()))?,
    ))
}

/// `POST /v1/mod/reports/{id}/claim`
pub async fn claim_report(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.store.claim_report(&user, &id)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `POST /v1/mod/reports/{id}/resolve`
pub async fn resolve_report(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<ResolveReport>,
) -> Result<Json<ReportAck>, ApiError> {
    Ok(Json(state.store.resolve_report(&user, &id, body)?))
}

/// `GET /v1/mod/users?q=`
pub async fn users(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Query(query): Query<BoolQuery>,
) -> Result<Json<Vec<ModUser>>, ApiError> {
    Ok(Json(
        state
            .store
            .mod_users(&user, query.q.as_deref().unwrap_or(""))?,
    ))
}

/// `POST /v1/mod/users/{id}/action`
pub async fn user_action(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    ApiJson(mut body): ApiJson<UserAction>,
) -> Result<Json<ModUser>, ApiError> {
    body.user_id = id.clone();
    let updated = state.store.user_action(&user, &id, body)?;
    Ok(Json(updated))
}

#[derive(Deserialize)]
pub struct ReverseRequest {
    pub reason: String,
}

/// `POST /v1/mod/actions/{id}/reverse`
pub async fn reverse_action(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<ReverseRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.store.reverse_action(&user, &id, &body.reason)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `GET /v1/mod/appeals`
pub async fn appeals(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<Vec<AppealView>>, ApiError> {
    Ok(Json(state.store.mod_appeals(&user)?))
}

/// `POST /v1/mod/appeals/{id}/claim`
pub async fn claim_appeal(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<AppealView>, ApiError> {
    Ok(Json(state.store.claim_appeal(&user, &id)?))
}

/// `POST /v1/mod/appeals/{id}/decide`
pub async fn decide_appeal(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<AppealDecision>,
) -> Result<Json<AppealView>, ApiError> {
    Ok(Json(state.store.decide_appeal(&user, &id, body)?))
}

/// `GET /v1/mod/audit?limit=`
pub async fn audit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Query(query): Query<BoolQuery>,
) -> Result<Json<Vec<AuditEntry>>, ApiError> {
    Ok(Json(
        state
            .store
            .audit_log(&user, query.limit.unwrap_or(60).clamp(1, 200))?,
    ))
}

/// `GET /v1/mod/audit/verify` — administrators only.
pub async fn verify_audit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<AuditVerification>, ApiError> {
    Ok(Json(state.store.verify_audit(&user)?))
}

/// `GET /v1/mod/evidence` — administrators only.
pub async fn evidence_list(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<Vec<EvidenceEntry>>, ApiError> {
    Ok(Json(state.store.evidence_list(&user)?))
}

/// `GET /v1/mod/evidence/{id}` — administrators only; every read is written to the audit log.
pub async fn evidence_get(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(state.store.evidence_snapshot(&user, &id)?))
}

#[derive(Deserialize)]
pub struct RoleRequest {
    pub username: String,
    pub role: Role,
}

/// `POST /v1/admin/roles` — administrator only.
pub async fn set_role(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ApiJson(body): ApiJson<RoleRequest>,
) -> Result<Json<Profile>, ApiError> {
    Ok(Json(state.store.set_role(&user, &body.username, body.role)?))
}
