//! Player-facing endpoints: accounts, feed, posts, comments, reactions, uploads, profiles,
//! blocks, reports, notifications and appeals.

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use dusk_community::model::*;
use dusk_community::store::StoreResult as StoreResult2;
use serde::Deserialize;

use crate::{
    bearer_token, maybe_bootstrap_admin, ApiError, ApiJson, AppState, AuthUser, MaybeUser,
};

async fn blocking<T, F>(f: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|_| ApiError::internal())
}

/// `GET /v1/health`
pub async fn health(State(state): State<AppState>) -> Json<Health> {
    Json(state.store.health(state.registrations))
}

#[derive(Deserialize)]
pub struct RegisterRequest {
    pub username: String,
    pub display_name: String,
    pub password: String,
}

/// `POST /v1/auth/register` — creates an account and signs it in.
pub async fn register(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<RegisterRequest>,
) -> Result<(StatusCode, Json<Session>), ApiError> {
    if !state.registrations {
        return Err(ApiError::forbidden(
            "Registrations are closed on this server.",
        ));
    }
    // Registrations are limited globally (no IP addresses are stored); sign-in and every
    // signed-in action are limited per account.
    state.limiter.check("register", "*")?;
    let store = state.store.clone();
    let username = body.username.clone();
    let session = blocking(move || store.register(&username, &body.display_name, &body.password))
        .await??;
    // The first administrator can be created by naming it in DUSK_COMMUNITY_BOOTSTRAP_ADMIN
    // before the account exists. This only ever fires while there are zero administrators.
    let mut session = session;
    if let Some(bootstrap) = state.bootstrap_admin.as_deref() {
        let normalized = normalize_username(&body.username);
        if bootstrap == normalized && maybe_bootstrap_admin(&state.store, &normalized)? {
            let store = state.store.clone();
            let token = session.token.clone();
            let (token, profile) = blocking(move || -> StoreResult2<(String, Profile)> {
                let user = store.user_for_token(&token)?;
                let profile = store.me(&user)?;
                Ok((token, profile))
            })
            .await??;
            session = Session { token, user: profile };
        }
    }
    Ok((StatusCode::CREATED, Json(session)))
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

/// `POST /v1/auth/login` — returns a fresh session token. Failures are deliberately uniform.
pub async fn login(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<LoginRequest>,
) -> Result<Json<Session>, ApiError> {
    let key = normalize_username(&body.username);
    state.limiter.check("login", &key)?;
    let store = state.store.clone();
    let username = body.username.clone();
    let session = blocking(move || store.login(&username, &body.password)).await??;
    Ok(Json(session))
}

/// `POST /v1/auth/logout` — invalidates the bearer token used for this call.
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let token = bearer_token(&headers).ok_or_else(|| ApiError::unauthorized("Sign in to continue."))?;
    let store = state.store.clone();
    blocking(move || store.logout(&token)).await??;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `GET /v1/me`
pub async fn me(State(state): State<AppState>, AuthUser(user): AuthUser) -> Result<Json<Profile>, ApiError> {
    Ok(Json(state.store.me(&user)?))
}

#[derive(Deserialize)]
pub struct UpdateMeRequest {
    pub display_name: Option<String>,
    pub bio: Option<String>,
}

/// `PATCH /v1/me` — updates display name and bio.
pub async fn update_me(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ApiJson(body): ApiJson<UpdateMeRequest>,
) -> Result<Json<Profile>, ApiError> {
    state.limiter.check("profile", &user.id)?;
    let profile = state
        .store
        .update_me(&user, body.display_name.as_deref(), body.bio.as_deref())?;
    Ok(Json(profile))
}

#[derive(Deserialize, Default)]
pub struct FeedParams {
    pub category: Option<String>,
    pub sort: Option<String>,
    pub q: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<usize>,
}

/// `GET /v1/feed`
pub async fn feed(
    State(state): State<AppState>,
    MaybeUser(viewer): MaybeUser,
    Query(params): Query<FeedParams>,
) -> Result<Json<FeedPage>, ApiError> {
    let category = match params.category.as_deref() {
        None | Some("") | Some("all") => None,
        Some(slug) => Some(
            Category::from_slug(slug)
                .ok_or_else(|| ApiError::bad("Unknown feed category."))?,
        ),
    };
    let sort = match params.sort.as_deref() {
        Some("popular") => Sort::Popular,
        _ => Sort::Newest,
    };
    let q = params.q.unwrap_or_default();
    if !q.trim().is_empty() {
        if let Some(v) = viewer.as_ref() {
            state.limiter.check("search", &v.id)?;
        }
    }
    let page = state.store.feed(
        viewer.as_ref(),
        &FeedQuery {
            category,
            sort,
            q,
            cursor: params.cursor.filter(|c| !c.is_empty()),
            limit: params.limit.unwrap_or(PAGE),
        },
    )?;
    Ok(Json(page))
}

/// `POST /v1/posts` — creates a post (or holds it for review). Validation and moderation run
/// on the server before anything is written.
pub async fn create_post(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ApiJson(draft): ApiJson<PostDraft>,
) -> Result<(StatusCode, Json<PostView>), ApiError> {
    state.limiter.check("post", &user.id)?;
    let post = state.store.create_post(&user, draft)?;
    Ok((StatusCode::CREATED, Json(post)))
}

/// `GET /v1/posts/{id}` — unpublished posts are only visible to their author and staff.
pub async fn get_post(
    State(state): State<AppState>,
    MaybeUser(viewer): MaybeUser,
    Path(id): Path<String>,
) -> Result<Json<PostView>, ApiError> {
    Ok(Json(state.store.get_post(viewer.as_ref(), &id)?))
}

/// `PATCH /v1/posts/{id}` — author-only edit; moderation runs again.
pub async fn edit_post(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    ApiJson(edit): ApiJson<PostEdit>,
) -> Result<Json<PostView>, ApiError> {
    state.limiter.check("edit", &user.id)?;
    Ok(Json(state.store.edit_post(&user, &id, edit)?))
}

/// `DELETE /v1/posts/{id}` — the author deletes; staff removal is audited.
pub async fn delete_post(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.store.delete_post(&user, &id)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `GET /v1/posts/{id}/comments`
pub async fn comments(
    State(state): State<AppState>,
    MaybeUser(viewer): MaybeUser,
    Path(id): Path<String>,
) -> Result<Json<Vec<CommentView>>, ApiError> {
    Ok(Json(state.store.comments(viewer.as_ref(), &id)?))
}

/// `POST /v1/posts/{id}/comments`
pub async fn create_comment(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<CommentDraft>,
) -> Result<(StatusCode, Json<CommentView>), ApiError> {
    state.limiter.check("comment", &user.id)?;
    let comment = state.store.create_comment(&user, &id, draft)?;
    Ok((StatusCode::CREATED, Json(comment)))
}

#[derive(Deserialize)]
pub struct CommentEditRequest {
    pub body: String,
}

/// `PATCH /v1/comments/{id}`
pub async fn edit_comment(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<CommentEditRequest>,
) -> Result<Json<CommentView>, ApiError> {
    state.limiter.check("edit", &user.id)?;
    Ok(Json(state.store.edit_comment(&user, &id, &body.body)?))
}

/// `DELETE /v1/comments/{id}`
pub async fn delete_comment(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.store.delete_comment(&user, &id)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ReactRequest {
    pub target_kind: TargetKind,
    pub target_id: String,
    pub kind: ReactionKind,
}

/// `POST /v1/reactions` — toggles a reaction on a post or comment.
pub async fn react(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ApiJson(body): ApiJson<ReactRequest>,
) -> Result<Json<ReactionResult>, ApiError> {
    state.limiter.check("reaction", &user.id)?;
    Ok(Json(
        state
            .store
            .react(&user, body.target_kind, &body.target_id, body.kind)?,
    ))
}

/// `POST /v1/uploads` — the raw image bytes are the request body.
pub async fn upload(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    bytes: Bytes,
) -> Result<(StatusCode, Json<Attachment>), ApiError> {
    state.limiter.check("upload", &user.id)?;
    let store = state.store.clone();
    let attachment = blocking(move || store.create_upload(&user, &bytes)).await??;
    Ok((StatusCode::CREATED, Json(attachment)))
}

/// `GET /v1/attachments/{id}` — serves re-encoded PNG bytes when the viewer may see them.
pub async fn attachment(
    State(state): State<AppState>,
    MaybeUser(viewer): MaybeUser,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let bytes = state.store.attachment_bytes(viewer.as_ref(), &id)?;
    Ok((
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
            (header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300")),
            (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        ],
        bytes,
    )
        .into_response())
}

/// `GET /v1/users/{username}` — a public profile plus the viewer's relationship to it.
pub async fn profile(
    State(state): State<AppState>,
    MaybeUser(viewer): MaybeUser,
    Path(username): Path<String>,
) -> Result<Json<ProfileView>, ApiError> {
    Ok(Json(state.store.profile(viewer.as_ref(), &username)?))
}

/// `POST /v1/users/{id}/block`
pub async fn block(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Relation>, ApiError> {
    Ok(Json(state.store.set_block(&user, &id, true)?))
}

/// `DELETE /v1/users/{id}/block`
pub async fn unblock(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Relation>, ApiError> {
    Ok(Json(state.store.set_block(&user, &id, false)?))
}

/// `POST /v1/users/{id}/mute`
pub async fn mute(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Relation>, ApiError> {
    Ok(Json(state.store.set_mute(&user, &id, true)?))
}

/// `DELETE /v1/users/{id}/mute`
pub async fn unmute(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Relation>, ApiError> {
    Ok(Json(state.store.set_mute(&user, &id, false)?))
}

/// `POST /v1/reports`
pub async fn file_report(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ApiJson(draft): ApiJson<ReportDraft>,
) -> Result<(StatusCode, Json<ReportAck>), ApiError> {
    state.limiter.check("report", &user.id)?;
    let ack = state.store.file_report(&user, draft)?;
    Ok((StatusCode::CREATED, Json(ack)))
}

/// `GET /v1/reports/mine`
pub async fn my_reports(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<Vec<MyReport>>, ApiError> {
    Ok(Json(state.store.my_reports(&user)?))
}

/// `GET /v1/notifications`
pub async fn notifications(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<Vec<Notification>>, ApiError> {
    Ok(Json(state.store.notifications(&user)?))
}

/// `POST /v1/notifications/read`
pub async fn notifications_read(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.store.mark_notifications_read(&user)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `GET /v1/actions/mine`
pub async fn my_actions(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<Vec<MyAction>>, ApiError> {
    Ok(Json(state.store.my_actions(&user)?))
}

/// `POST /v1/appeals`
pub async fn file_appeal(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ApiJson(draft): ApiJson<AppealDraft>,
) -> Result<(StatusCode, Json<AppealView>), ApiError> {
    state.limiter.check("appeal", &user.id)?;
    let appeal = state.store.file_appeal(&user, draft)?;
    Ok((StatusCode::CREATED, Json(appeal)))
}

/// `GET /v1/appeals/mine`
pub async fn my_appeals(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<Vec<AppealView>>, ApiError> {
    Ok(Json(state.store.my_appeals(&user)?))
}
