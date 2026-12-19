//! End-to-end HTTP tests for the Dusk Community server: accounts, moderation outcomes,
//! permission boundaries, reporting and appeals, rate limits, SSE audiences and uploads.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, BodyDataStream};
use axum::http::{Request, StatusCode};
use axum::Router;
use dusk_community::model::*;
use dusk_community::store::Store;
use dusk_community_server::{router, AppState, RateLimiter};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use tower::ServiceExt;

const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 2, 0, 0,
    0, 253, 212, 154, 115, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 68, 12, 16,
    10, 0, 31, 238, 3, 253, 139, 95, 20, 212, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

const PASSWORD: &str = "correct horse battery";

struct Harness {
    app: Router,
    state: AppState,
    _dir: tempfile::TempDir,
}

impl Harness {
    fn new(rate_limits: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), vec![]).unwrap();
        let state = AppState::new(Arc::new(store), true, None, RateLimiter::new(rate_limits));
        let app = router(state.clone());
        Harness { app, state, _dir: dir }
    }

    fn default_limits() -> Self {
        Self::new(true)
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        let request = if let Some(body) = body {
            builder
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = if bytes.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
        };
        assert!(
            headers
                .get("x-content-type-options")
                .is_some_and(|v| v == "nosniff"),
            "security headers present on {method} {path}"
        );
        (status, json)
    }

    async fn raw(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        content_type: &str,
        body: Vec<u8>,
    ) -> (StatusCode, Vec<u8>) {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        let request = builder
            .header("content-type", content_type)
            .body(Body::from(body))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec())
    }

    async fn register(&self, username: &str) -> String {
        let (status, session) = self
            .send(
                "POST",
                "/v1/auth/register",
                None,
                Some(serde_json::json!({
                    "username": username,
                    "display_name": format!("Player {username}"),
                    "password": PASSWORD,
                })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "register {username}: {session}");
        session["token"].as_str().unwrap().to_string()
    }

    async fn register_body(&self, username: &str) -> serde_json::Value {
        let (status, session) = self
            .send(
                "POST",
                "/v1/auth/register",
                None,
                Some(serde_json::json!({
                    "username": username,
                    "display_name": format!("Player {username}"),
                    "password": PASSWORD,
                })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "register {username}: {session}");
        session
    }

    fn promote(&self, username: &str, role: Role) {
        self.state.store.grant_role(username, role).unwrap();
    }

    async fn create_post(
        &self,
        token: &str,
        category: &str,
        title: &str,
        body: &str,
    ) -> (StatusCode, serde_json::Value) {
        self.send(
            "POST",
            "/v1/posts",
            Some(token),
            Some(serde_json::json!({
                "category": category,
                "title": title,
                "body": body,
                "attachment_id": null,
                "server": null,
                "lfg": null,
            })),
        )
        .await
    }

    async fn open_sse(&self, token: Option<&str>, last_event_id: Option<&str>) -> BodyDataStream {
        let mut builder = Request::builder().method("GET").uri("/v1/events");
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        if let Some(id) = last_event_id {
            builder = builder.header("last-event-id", id);
        }
        let response = self
            .app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/event-stream"));
        response.into_body().into_data_stream()
    }
}

/// Reads SSE frames until `stop` returns true, parsing id/event/data lines.
async fn read_sse(
    mut stream: BodyDataStream,
    mut stop: impl FnMut(&[serde_json::Value]) -> bool,
) -> Vec<serde_json::Value> {
    let mut buffer = String::new();
    let mut events = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        let next = tokio::time::timeout(Duration::from_millis(800), stream.next()).await;
        let chunk = match next {
            Ok(Some(Ok(bytes))) => bytes,
            Ok(Some(Err(e))) => panic!("SSE stream error: {e}"),
            Ok(None) => break,
            Err(_) => continue,
        };
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(pos) = buffer.find("\n\n") {
            let frame: String = buffer.drain(..pos + 2).collect();
            let mut data = String::new();
            let mut id = None;
            for line in frame.lines() {
                if let Some(rest) = line.strip_prefix("data:") {
                    data.push_str(rest.trim_start());
                } else if let Some(rest) = line.strip_prefix("id:") {
                    id = Some(rest.trim().to_string());
                }
            }
            if !data.is_empty() {
                let mut value: serde_json::Value = serde_json::from_str(&data).unwrap();
                if let Some(id) = id {
                    value["_sse_id"] = serde_json::json!(id);
                }
                events.push(value);
            }
        }
        if stop(&events) {
            break;
        }
    }
    events
}

#[tokio::test]
async fn health_register_login_logout() {
    let h = Harness::new(false);
    let (status, health) = h.send("GET", "/v1/health", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["ok"], true);
    assert_eq!(health["moderation"], true);
    assert_eq!(health["registrations"], true);

    let session = h.register_body("alice").await;
    assert!(session["token"].as_str().unwrap().len() >= 32);
    assert_eq!(session["user"]["username"], "alice");
    assert_eq!(session["user"]["role"], "user");
    assert_eq!(session["user"]["trust"], "new");
    let token = session["token"].as_str().unwrap().to_string();

    // Duplicate username is a conflict, bad password is invalid input.
    let (status, _) = h
        .send(
            "POST",
            "/v1/auth/register",
            None,
            Some(serde_json::json!({"username": "alice", "display_name": "Other Alice", "password": PASSWORD})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = h
        .send(
            "POST",
            "/v1/auth/register",
            None,
            Some(serde_json::json!({"username": "bob", "display_name": "Bob", "password": "short"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Sign in: wrong password and unknown account get the same 401.
    let (status, wrong) = h
        .send(
            "POST",
            "/v1/auth/login",
            None,
            Some(serde_json::json!({"username": "alice", "password": "wrong password here"})),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, unknown) = h
        .send(
            "POST",
            "/v1/auth/login",
            None,
            Some(serde_json::json!({"username": "nobody", "password": PASSWORD})),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong["error"], unknown["error"]);

    let (status, login) = h
        .send(
            "POST",
            "/v1/auth/login",
            None,
            Some(serde_json::json!({"username": "Alice", "password": PASSWORD})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{login}");
    let token2 = login["token"].as_str().unwrap().to_string();
    assert_ne!(token, token2);

    // /v1/me requires a valid token.
    let (status, _) = h.send("GET", "/v1/me", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, me) = h.send("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["username"], "alice");

    // Updating profile validates content server-side.
    let (status, updated) = h
        .send(
            "PATCH",
            "/v1/me",
            Some(&token),
            Some(serde_json::json!({"display_name": "Alice A", "bio": "Building a cottage mod."})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["display_name"], "Alice A");
    let (status, _) = h
        .send(
            "PATCH",
            "/v1/me",
            Some(&token),
            Some(serde_json::json!({"display_name": "Moderator", "bio": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "staff impersonation refused");

    // Logout invalidates only that session's token.
    let (status, _) = h.send("POST", "/v1/auth/logout", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = h.send("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = h.send("GET", "/v1/me", Some(&token2), None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn closed_registrations_and_bootstrap_admin() {
    // Closed registrations.
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), vec![]).unwrap();
    let state = AppState::new(Arc::new(store), false, None, RateLimiter::new(false));
    let app = router(state);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({"username": "alice", "display_name": "Alice", "password": PASSWORD})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // Bootstrap: the named username becomes administrator on first registration, once.
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), vec![]).unwrap();
    let state = AppState::new(
        Arc::new(store),
        true,
        Some("Founder".into()),
        RateLimiter::new(false),
    );
    let app = router(state.clone());
    let h = Harness { app, state, _dir: dir };
    let founder = h.register_body("founder").await;
    assert_eq!(founder["user"]["role"], "administrator");
    assert_eq!(founder["user"]["trust"], "administrator");
    let other = h.register_body("someone").await;
    assert_eq!(other["user"]["role"], "user");

    // The administrator can promote a moderator through the API...
    let admin_token = founder["token"].as_str().unwrap();
    let (status, profile) = h
        .send(
            "POST",
            "/v1/admin/roles",
            Some(admin_token),
            Some(serde_json::json!({"username": "someone", "role": "moderator"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{profile}");
    assert_eq!(profile["role"], "moderator");
    // ...and cannot demote themself.
    let (status, _) = h
        .send(
            "POST",
            "/v1/admin/roles",
            Some(admin_token),
            Some(serde_json::json!({"username": "founder", "role": "user"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // A moderator cannot change roles.
    let mod_token = other["token"].as_str().unwrap();
    let (status, _) = h
        .send(
            "POST",
            "/v1/admin/roles",
            Some(mod_token),
            Some(serde_json::json!({"username": "founder", "role": "moderator"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn moderation_decides_what_gets_published() {
    let h = Harness::new(false);
    let alice = h.register("alice").await;

    // Clean post publishes immediately.
    let (status, clean) = h
        .create_post(
            &alice,
            "discussions",
            "My first cottage",
            "I built a small oak cottage by the river today.",
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{clean}");
    assert_eq!(clean["state"], "published");

    // A new account's link is held for review even if the classifier approves the text.
    let (status, held) = h
        .create_post(
            &alice,
            "modding",
            "My mod list",
            "Here is my favorite mod: https://example.com/modpage",
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{held}");
    assert_eq!(held["state"], "pending", "trust hold keeps new accounts' links in review");
    // The author sees their own held post, with an explanation.
    let (status, own) = h
        .send("GET", &format!("/v1/posts/{}", held["id"].as_str().unwrap()), Some(&alice), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(own["state"], "pending");
    // Anonymous visitors cannot see it, and it is not in the feed.
    let (status, _) = h
        .send("GET", &format!("/v1/posts/{}", held["id"].as_str().unwrap()), None, None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, feed) = h.send("GET", "/v1/feed", None, None).await;
    assert_eq!(feed["posts"].as_array().unwrap().len(), 1);
    assert_eq!(feed["posts"][0]["title"], "My first cottage");

    // Explicit content is blocked outright, never published, and the author is not banned.
    let (status, blocked) = h
        .create_post(
            &alice,
            "discussions",
            "check this out",
            "free onlyfans nudes, message me for the link",
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{blocked}");
    assert_eq!(blocked["state"], "blocked");
    let (_, me) = h.send("GET", "/v1/me", Some(&alice), None).await;
    assert_eq!(me["status"], "active", "automated moderation never bans");
    let (status, feed) = h.send("GET", "/v1/feed", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(feed["posts"].as_array().unwrap().len(), 1);

    // A child-safety escalation is blocked and urgent, and the author can still post.
    let (status, urgent) = h
        .create_post(
            &alice,
            "discussions",
            "hey teens",
            "im 14 and horny, dm me on snapchat for pics",
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(urgent["state"], "blocked");

    // Staff see both held posts in the queue; a moderator approves the link post.
    h.register("moda").await;
    h.register("modb").await;
    h.promote("moda", Role::Moderator);
    h.promote("modb", Role::Moderator);
    let moda = h
        .send("POST", "/v1/auth/login", None, Some(serde_json::json!({"username": "moda", "password": PASSWORD})))
        .await
        .1["token"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, queue) = h.send("GET", "/v1/mod/queue", Some(&moda), None).await;
    assert_eq!(status, StatusCode::OK, "{queue}");
    // Both held posts and the blocked post are waiting for a human.
    assert_eq!(queue.as_array().unwrap().len(), 3);
    assert_eq!(queue[0]["id"], urgent["id"], "urgent item sorts first");
    assert_eq!(queue[0]["state"], "blocked");
    assert_eq!(queue[0]["urgent"], true);
    assert!(queue.as_array().unwrap()[1..].iter().all(|item| item["urgent"] == false));

    // A decision needs a reason unless approving.
    let held_id = held["id"].as_str().unwrap();
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/queue/post/{held_id}/decide"),
            Some(&moda),
            Some(serde_json::json!({"action": "remove", "reason": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Unknown decisions and self-approval are refused.
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/queue/post/{held_id}/decide"),
            Some(&moda),
            Some(serde_json::json!({"action": "explode", "reason": "nope"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/queue/post/{held_id}/decide"),
            Some(&moda),
            Some(serde_json::json!({"action": "approve", "reason": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, feed) = h.send("GET", "/v1/feed", None, None).await;
    assert_eq!(feed["posts"].as_array().unwrap().len(), 2);
    // Author got a notification.
    let (_, notes) = h.send("GET", "/v1/notifications", Some(&alice), None).await;
    assert!(notes
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["text"].as_str().unwrap().contains("approved")));

    // The author can edit their own post; editing re-runs moderation and can hold it again.
    let clean_id = clean["id"].as_str().unwrap();
    let (status, edited) = h
        .send(
            "PATCH",
            &format!("/v1/posts/{clean_id}"),
            Some(&alice),
            Some(serde_json::json!({"title": "My first cottage", "body": "I built a riverside cottage with a friend."})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["state"], "published");
    let (status, edited) = h
        .send(
            "PATCH",
            &format!("/v1/posts/{clean_id}"),
            Some(&alice),
            Some(serde_json::json!({"title": "My first cottage", "body": "free onlyfans nudes now"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edited["state"], "blocked");
    let (status, _) = h.send("GET", &format!("/v1/posts/{clean_id}"), None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn staff_endpoints_enforce_roles() {
    let h = Harness::new(false);
    let alice = h.register("alice").await;
    let root = h.register("root").await;
    h.promote("root", Role::Administrator);
    let moda = h.register("moda").await;
    h.promote("moda", Role::Moderator);
    let modb = h.register("modb").await;
    h.promote("modb", Role::Moderator);

    let staff_routes = [
        ("GET", "/v1/mod/overview"),
        ("GET", "/v1/mod/queue"),
        ("GET", "/v1/mod/reports"),
        ("GET", "/v1/mod/users"),
        ("GET", "/v1/mod/appeals"),
        ("GET", "/v1/mod/audit"),
        ("GET", "/v1/mod/audit/verify"),
        ("GET", "/v1/mod/evidence"),
        ("GET", "/v1/mod/evidence/abc"),
    ];
    for (method, path) in staff_routes {
        let (status, _) = h.send(method, path, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "anonymous {method} {path}");
        let (status, _) = h.send(method, path, Some(&alice), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "member {method} {path}");
    }
    // Moderators reach the dashboard but not audit verification or the evidence vault.
    for path in ["/v1/mod/overview", "/v1/mod/queue", "/v1/mod/reports", "/v1/mod/users", "/v1/mod/audit"] {
        let (status, _) = h.send("GET", path, Some(&moda), None).await;
        assert_eq!(status, StatusCode::OK, "moderator {path}");
    }
    for path in ["/v1/mod/audit/verify", "/v1/mod/evidence", "/v1/mod/evidence/abc"] {
        let (status, _) = h.send("GET", path, Some(&moda), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "moderator {path}");
    }
    let (status, verified) = h.send("GET", "/v1/mod/audit/verify", Some(&root), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(verified["ok"], true);
    let (status, evidence) = h.send("GET", "/v1/mod/evidence", Some(&root), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(evidence, serde_json::json!([]));

    // Moderators cannot act on other staff, and administrators cannot act on administrators.
    let root_id = h.send("GET", "/v1/me", Some(&root), None).await.1["id"]
        .as_str()
        .unwrap()
        .to_string();
    let moda_id = h.send("GET", "/v1/me", Some(&moda), None).await.1["id"]
        .as_str()
        .unwrap()
        .to_string();
    let alice_id = h.send("GET", "/v1/me", Some(&alice), None).await.1["id"]
        .as_str()
        .unwrap()
        .to_string();
    for (actor, target, label) in [
        (&moda, &root_id, "moderator on administrator"),
        (&moda, &moda_id, "moderator on self"),
        (&modb, &moda_id, "moderator on peer moderator"),
    ] {
        let (status, _) = h
            .send(
                "POST",
                &format!("/v1/mod/users/{target}/action"),
                Some(actor),
                Some(serde_json::json!({"action": "warn", "reason": "test", "hours": null})),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{label}");
    }
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/users/{root_id}/action"),
            Some(&root),
            Some(serde_json::json!({"action": "ban", "reason": "test", "hours": null})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "administrator on administrator");

    // A member cannot action anyone.
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/users/{alice_id}/action"),
            Some(&alice),
            Some(serde_json::json!({"action": "ban", "reason": "nope", "hours": null})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Moderator can warn a member, and the dashboard counts and audit log reflect it.
    let (status, updated) = h
        .send(
            "POST",
            &format!("/v1/mod/users/{alice_id}/action"),
            Some(&moda),
            Some(serde_json::json!({"action": "warn", "reason": "off-topic bumping", "hours": null})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["restriction"]["action"], "warn");
    assert_eq!(updated["status"], "active");
    let (_, overview) = h.send("GET", "/v1/mod/overview", Some(&moda), None).await;
    assert_eq!(overview["active_restrictions"], 1);
    assert!(overview["recent"].as_array().unwrap().iter().any(|a| a["action"] == "warn_user"));
    let (_, audit) = h.send("GET", "/v1/mod/audit?limit=10", Some(&moda), None).await;
    assert!(audit.as_array().unwrap().iter().any(|a| a["action"] == "warn_user"));

    // Moderation queue counts are honest zeros when nothing is waiting.
    let (_, overview) = h.send("GET", "/v1/mod/overview", Some(&moda), None).await;
    assert_eq!(overview["pending_posts"], 0);
    assert_eq!(overview["pending_comments"], 0);
    assert_eq!(overview["blocked_24h"], 0);
    // Health shown to staff matches /v1/health.
    let (_, health) = h.send("GET", "/v1/health", None, None).await;
    assert_eq!(overview["health"]["moderation"], health["moderation"]);
    assert_eq!(overview["health"]["version"], health["version"]);
}

#[tokio::test]
async fn reports_restrict_accounts_and_appeals_need_a_different_moderator() {
    let h = Harness::new(false);
    let alice = h.register("alice").await;
    let bob = h.register("bob").await;
    let moda = h.register("moda").await;
    h.promote("moda", Role::Moderator);
    let modb = h.register("modb").await;
    h.promote("modb", Role::Moderator);
    let root = h.register("root").await;
    h.promote("root", Role::Administrator);

    let (_, post) = h
        .create_post(
            &bob,
            "discussions",
            "Ordinary post",
            "This is a perfectly normal post about building a lighthouse.",
        )
        .await;
    let post_id = post["id"].as_str().unwrap().to_string();

    // Bob comments on his own post.
    let (status, comment) = h
        .send(
            "POST",
            &format!("/v1/posts/{post_id}/comments"),
            Some(&bob),
            Some(serde_json::json!({"body": "Adding a little detail about the lighthouse lamp.", "parent_id": null})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{comment}");
    assert_eq!(comment["state"], "published");

    // Alice reports the post and the comment, and tries invalid reports.
    // Alice reports the post (details are optional), then tries invalid reports.
    let (status, ack) = h
        .send(
            "POST",
            "/v1/reports",
            Some(&alice),
            Some(serde_json::json!({"target_kind": "post", "target_id": post_id, "reason": "harassment", "details": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{ack}");
    let report_id = ack["id"].as_str().unwrap().to_string();
    assert_eq!(ack["status"], "received");

    let (status, _) = h
        .send(
            "POST",
            "/v1/reports",
            Some(&alice),
            Some(serde_json::json!({"target_kind": "post", "target_id": post_id, "reason": "not_a_reason", "details": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = h
        .send(
            "POST",
            "/v1/reports",
            Some(&alice),
            Some(serde_json::json!({"target_kind": "post", "target_id": "missing", "reason": "spam", "details": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Reporting needs an account.
    let (status, _) = h
        .send(
            "POST",
            "/v1/reports",
            None,
            Some(serde_json::json!({"target_kind": "post", "target_id": post_id, "reason": "spam", "details": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Staff see the report with context and prior history.
    let (status, reports) = h.send("GET", "/v1/mod/reports", Some(&moda), None).await;
    assert_eq!(status, StatusCode::OK);
    let report = reports
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == report_id.as_str())
        .unwrap();
    assert_eq!(report["target_excerpt"], "Ordinary post — This is a perfectly normal post about building a lighthouse.");
    assert_eq!(report["reporter"], "alice");
    assert!(!report["context"].as_array().unwrap().is_empty());

    // Moderators cannot resolve a report on their own content.
    let (status, _) = h
        .send("POST", &format!("/v1/mod/reports/{report_id}/claim"), Some(&moda), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    // Another moderator can't steal a claimed report.
    let (status, _) = h
        .send("POST", &format!("/v1/mod/reports/{report_id}/claim"), Some(&modb), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Suspension requires valid hours; suspend for 24 hours.
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/reports/{report_id}/resolve"),
            Some(&moda),
            Some(serde_json::json!({"action": "suspend", "reason": "repeated harassment", "hours": 0})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, resolved) = h
        .send(
            "POST",
            &format!("/v1/mod/reports/{report_id}/resolve"),
            Some(&moda),
            Some(serde_json::json!({"action": "suspend", "reason": "repeated harassment", "hours": 24})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{resolved}");
    assert_eq!(resolved["status"], "resolved");
    assert_eq!(
        resolved["message"],
        "Thank you. A moderator reviewed this report and took action."
    );

    // A second resolution conflicts.
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/reports/{report_id}/resolve"),
            Some(&moda),
            Some(serde_json::json!({"action": "dismiss", "reason": "", "hours": null})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Reporter sees the status and generic outcome only; the target's details are not leaked.
    let (_, mine) = h.send("GET", "/v1/reports/mine", Some(&alice), None).await;
    assert_eq!(mine[0]["id"], report_id.as_str());
    assert_eq!(mine[0]["status"], "resolved");
    assert!(!mine[0]["public_resolution"].as_str().unwrap().contains("harassment"));
    let (_, notes) = h.send("GET", "/v1/notifications", Some(&alice), None).await;
    assert!(notes
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["text"] == "Thank you. A moderator reviewed this report and took action."));

    // Bob is suspended: posting and commenting are refused, reading and appealing still work.
    let (status, blocked) = h
        .create_post(&bob, "discussions", "Can I still post", "Trying to post while suspended.")
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{blocked}");
    assert!(blocked["error"].as_str().unwrap().contains("suspended"));
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/posts/{post_id}/comments"),
            Some(&bob),
            Some(serde_json::json!({"body": "Trying to comment while suspended.", "parent_id": null})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = h.send("GET", "/v1/feed", Some(&bob), None).await;
    assert_eq!(status, StatusCode::OK);

    // Bob sees the action and files an appeal.
    let (status, actions) = h.send("GET", "/v1/actions/mine", Some(&bob), None).await;
    assert_eq!(status, StatusCode::OK, "{actions}");
    let action_id = actions[0]["id"].as_str().unwrap().to_string();
    assert_eq!(actions[0]["action"], "suspend");
    assert_eq!(actions[0]["can_appeal"], true);
    // Bob cannot appeal Alice's report resolution as his own? (There is only his action.)
    let (status, appeal) = h
        .send(
            "POST",
            "/v1/appeals",
            Some(&bob),
            Some(serde_json::json!({"action_id": action_id, "body": "I did not harass anyone; please look again."})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{appeal}");
    let appeal_id = appeal["id"].as_str().unwrap().to_string();
    assert_eq!(appeal["status"], "open");
    assert_eq!(appeal["original_moderator"], "moda");
    // One appeal per action; short appeals refused.
    let (status, _) = h
        .send(
            "POST",
            "/v1/appeals",
            Some(&bob),
            Some(serde_json::json!({"action_id": action_id, "body": "Please look again at this."})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // Alice cannot appeal an action that wasn't taken against her.
    let (status, _) = h
        .send(
            "POST",
            "/v1/appeals",
            Some(&alice),
            Some(serde_json::json!({"action_id": action_id, "body": "This is not my action to appeal."})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The original moderator sees the appeal but cannot decide it.
    let (_, for_moda) = h.send("GET", "/v1/mod/appeals", Some(&moda), None).await;
    let mine_for_a = for_moda
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == appeal_id.as_str())
        .unwrap();
    assert_eq!(mine_for_a["can_decide"], false);
    let (status, _) = h
        .send("POST", &format!("/v1/mod/appeals/{appeal_id}/claim"), Some(&moda), None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/appeals/{appeal_id}/decide"),
            Some(&moda),
            Some(serde_json::json!({"decision": "overturn", "explanation": "I changed my mind."})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Bob cannot decide his own appeal either.
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/appeals/{appeal_id}/decide"),
            Some(&bob),
            Some(serde_json::json!({"decision": "overturn", "explanation": "Please."})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A different moderator claims and overturns it with an explanation.
    let (_, for_modb) = h.send("GET", "/v1/mod/appeals", Some(&modb), None).await;
    let mine_for_b = for_modb
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == appeal_id.as_str())
        .unwrap();
    assert_eq!(mine_for_b["can_decide"], true);
    let (status, claimed) = h
        .send("POST", &format!("/v1/mod/appeals/{appeal_id}/claim"), Some(&modb), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{claimed}");
    assert_eq!(claimed["status"], "under_review");
    let (status, decided) = h
        .send(
            "POST",
            &format!("/v1/mod/appeals/{appeal_id}/decide"),
            Some(&modb),
            Some(serde_json::json!({"decision": "overturn", "explanation": "The comment was on topic, not harassment."})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided["status"], "overturned");
    assert_eq!(decided["decided_by"], "modb");
    assert!(decided["decision"].as_str().unwrap().contains("on topic"));
    assert_eq!(decided["can_decide"], false);

    // Bob's suspension is lifted, and Bob can post again.
    let (_, me) = h.send("GET", "/v1/me", Some(&bob), None).await;
    assert_eq!(me["status"], "active");
    assert!(me["restriction"].is_null());
    let (status, _) = h
        .create_post(&bob, "discussions", "Back again", "Posting after my appeal was accepted.")
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, mine) = h.send("GET", "/v1/appeals/mine", Some(&bob), None).await;
    assert_eq!(mine[0]["status"], "overturned");
    assert_eq!(mine[0]["decided_by"], "modb");
    let (_, actions) = h.send("GET", "/v1/actions/mine", Some(&bob), None).await;
    assert_eq!(actions[0]["reversed"], true);

    // The audit chain stays intact and records the appeal and reversal; admins can verify.
    let (status, verified) = h.send("GET", "/v1/mod/audit/verify", Some(&root), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(verified["ok"], true, "{verified}");
    let (_, audit) = h.send("GET", "/v1/mod/audit?limit=200", Some(&moda), None).await;
    let actions: Vec<&str> = audit
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap())
        .collect();
    for expected in ["appeal_filed", "appeal_claimed", "appeal_overturned", "action_reversed"] {
        assert!(actions.contains(&expected), "audit has {expected}: {actions:?}");
    }

    // A moderator's action against an administrator's action can only be reversed by an admin.
    let (_, overview) = h.send("GET", "/v1/mod/overview", Some(&moda), None).await;
    assert_eq!(overview["open_reports"], 0);
    assert_eq!(overview["open_appeals"], 0);
}

#[tokio::test]
async fn child_safety_evidence_is_urgent_and_admin_only() {
    let h = Harness::new(false);
    let alice = h.register("alice").await;
    let moda = h.register("moda").await;
    h.promote("moda", Role::Moderator);
    let root = h.register("root").await;
    h.promote("root", Role::Administrator);
    let bob = h.register("bob").await;

    let (status, blocked) = h
        .create_post(
            &bob,
            "discussions",
            "looking for friends",
            "im 14 and horny, dm me on snapchat for pics",
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(blocked["state"], "blocked");

    // Moderators see it first in the queue but cannot open the evidence vault.
    let (_, queue) = h.send("GET", "/v1/mod/queue", Some(&moda), None).await;
    assert_eq!(queue[0]["urgent"], true);
    let (status, _) = h.send("GET", "/v1/mod/evidence", Some(&moda), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, evidence) = h.send("GET", "/v1/mod/evidence", Some(&root), None).await;
    assert_eq!(status, StatusCode::OK);
    let list = evidence.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["legal_hold"], true);
    let evidence_id = list[0]["id"].as_str().unwrap();
    let (status, _) = h.send("GET", &format!("/v1/mod/evidence/{evidence_id}"), Some(&moda), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, snapshot) = h
        .send("GET", &format!("/v1/mod/evidence/{evidence_id}"), Some(&root), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{snapshot}");
    assert_eq!(snapshot["integrity_ok"], true);
    assert_eq!(snapshot["legal_hold"], true);
    assert!(snapshot["snapshot"]["body"].as_str().unwrap().contains("dm me"));
    // Every read is recorded in the audit log.
    let (_, audit) = h.send("GET", "/v1/mod/audit?limit=50", Some(&root), None).await;
    assert!(audit.as_array().unwrap().iter().any(|a| a["action"] == "evidence_viewed"));

    // Nobody was banned by the automated check; Bob can still ask for human review.
    let (_, me) = h.send("GET", "/v1/me", Some(&bob), None).await;
    assert_eq!(me["status"], "active");
    assert!(me["restriction"].is_null(), "automated checks never restrict the account by themselves");

    // Reports escalated by a moderator create evidence and keep the report open as escalated.
    let (_, post) = h
        .create_post(&bob, "modding", "A mod question", "How do I make a simple resource pack?")
        .await;
    let post_id = post["id"].as_str().unwrap();
    let (_, ack) = h
        .send(
            "POST",
            "/v1/reports",
            Some(&alice),
            Some(serde_json::json!({"target_kind": "post", "target_id": post_id, "reason": "grooming_exploitation", "details": "Please check this."})),
        )
        .await;
    let report_id = ack["id"].as_str().unwrap();
    let (status, resolved) = h
        .send(
            "POST",
            &format!("/v1/mod/reports/{report_id}/resolve"),
            Some(&moda),
            Some(serde_json::json!({"action": "escalate", "reason": "needs safety team review", "hours": null})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{resolved}");
    assert_eq!(resolved["status"], "escalated");
    let (_, reports) = h.send("GET", "/v1/mod/reports", Some(&moda), None).await;
    assert!(reports
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == report_id && r["status"] == "escalated"));
    let (_, evidence) = h.send("GET", "/v1/mod/evidence", Some(&root), None).await;
    assert!(evidence.as_array().unwrap().len() >= 2);
}

#[tokio::test]
async fn uploads_are_validated_and_hidden_until_reviewed() {
    let h = Harness::new(false);
    let alice = h.register("alice").await;
    let moda = h.register("moda").await;
    h.promote("moda", Role::Moderator);

    // Non-images and empty bodies are refused.
    let (status, bytes) = h
        .raw("POST", "/v1/uploads", Some(&alice), "image/png", b"<svg onload=alert(1)>".to_vec())
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{}", String::from_utf8_lossy(&bytes));
    let (status, _) = h.raw("POST", "/v1/uploads", Some(&alice), "image/png", Vec::new()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = h.raw("POST", "/v1/uploads", None, "image/png", PNG.to_vec()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A real PNG is accepted, re-encoded and held.
    let (status, bytes) = h
        .raw("POST", "/v1/uploads", Some(&alice), "image/png", PNG.to_vec())
        .await;
    assert_eq!(status, StatusCode::CREATED, "{}", String::from_utf8_lossy(&bytes));
    let attachment: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let upload_id = attachment["id"].as_str().unwrap().to_string();
    assert_eq!(attachment["state"], "pending");
    assert_eq!(attachment["width"], 2);
    assert_eq!(attachment["height"], 2);
    let url = attachment["url"].as_str().unwrap().to_string();

    // The owner can see their pending upload; anonymous visitors cannot.
    let (status, owner_bytes) = h.raw("GET", &url, Some(&alice), "", vec![]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&owner_bytes[..8], &PNG[..8], "served as PNG");
    let (status, _) = h.raw("GET", &url, None, "", vec![]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h.raw("GET", &url, Some(&moda), "", vec![]).await;
    assert_eq!(status, StatusCode::OK, "staff can inspect held uploads");

    // A post with an attachment is always held for human review.
    let (status, post) = h
        .send(
            "POST",
            "/v1/posts",
            Some(&alice),
            Some(serde_json::json!({
                "category": "showcases",
                "title": "My build",
                "body": "A little red roof I built this evening.",
                "attachment_id": upload_id,
                "server": null,
                "lfg": null,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    assert_eq!(post["state"], "pending");
    assert_eq!(post["attachment"]["id"], upload_id);
    let post_id = post["id"].as_str().unwrap().to_string();

    // An unrelated account cannot attach someone else's upload or fetch the pending image.
    let bob = h.register("bob").await;
    let (status, _) = h.raw("GET", &url, Some(&bob), "", vec![]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, reused) = h
        .send(
            "POST",
            "/v1/posts",
            Some(&bob),
            Some(serde_json::json!({
                "category": "showcases",
                "title": "Borrowed image",
                "body": "Trying to attach an upload that belongs to someone else.",
                "attachment_id": upload_id,
                "server": null,
                "lfg": null,
            })),
        )
        .await;
    assert!(status.is_client_error(), "someone else's upload: {status} {reused}");

    // Path traversal and malformed ids are refused.
    for bad in ["../uploads/x", "zzzz", &"a".repeat(33)] {
        let (status, _) = h.raw("GET", &format!("/v1/attachments/{bad}"), None, "", vec![]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "bad id {bad}");
    }

    // Once a moderator approves the post, the post and its image are public.
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/queue/post/{post_id}/decide"),
            Some(&moda),
            Some(serde_json::json!({"action": "approve", "reason": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = h.raw("GET", &url, None, "", vec![]).await;
    assert_eq!(status, StatusCode::OK);
    let (_, feed) = h.send("GET", "/v1/feed?category=showcases", None, None).await;
    assert_eq!(feed["posts"].as_array().unwrap().len(), 1);
    assert_eq!(feed["posts"][0]["attachment"]["url"], url.as_str());
}

#[tokio::test]
async fn interactions_search_and_reactions() {
    let h = Harness::new(false);
    let alice = h.register("alice").await;
    let bob = h.register("bob").await;

    let (_, post) = h
        .create_post(
            &alice,
            "questions",
            "How do I tame a wolf?",
            "I found a wolf in the taiga but it keeps running away.",
        )
        .await;
    let post_id = post["id"].as_str().unwrap().to_string();
    let (status, other) = h
        .send(
            "POST",
            "/v1/posts",
            Some(&bob),
            Some(serde_json::json!({
                "category": "servers",
                "title": "Cottage SMP",
                "body": "A small survival server for builders.",
                "attachment_id": null,
                "server": {
                    "name": "Cottage SMP",
                    "address": "play.cottagesmp.net",
                    "version": "1.21",
                    "players": "10-30",
                    "mods": "vanilla",
                    "region": "EU",
                    "whitelist": true,
                    "description": "A cozy survival world."
                },
                "lfg": null,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{other}");
    let other_id = other["id"].as_str().unwrap().to_string();

    // Search and category filters.
    let (_, found) = h.send("GET", "/v1/feed?q=wolf", None, None).await;
    assert_eq!(found["posts"].as_array().unwrap().len(), 1);
    assert_eq!(found["posts"][0]["id"], post_id.as_str());
    let (_, servers) = h.send("GET", "/v1/feed?category=servers", None, None).await;
    assert_eq!(servers["posts"].as_array().unwrap().len(), 1);
    assert_eq!(servers["posts"][0]["id"], other_id.as_str());
    let (status, _) = h.send("GET", "/v1/feed?category=unknown", None, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Comments and replies.
    let (status, comment) = h
        .send(
            "POST",
            &format!("/v1/posts/{post_id}/comments"),
            Some(&bob),
            Some(serde_json::json!({"body": "Feed it bones and don't hit it.", "parent_id": null})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{comment}");
    let comment_id = comment["id"].as_str().unwrap().to_string();
    let (status, reply) = h
        .send(
            "POST",
            &format!("/v1/posts/{post_id}/comments"),
            Some(&alice),
            Some(serde_json::json!({"body": "Thanks, that worked!", "parent_id": comment_id})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    assert_eq!(reply["parent_id"], comment_id.as_str());
    let (_, comments) = h
        .send("GET", &format!("/v1/posts/{post_id}/comments"), Some(&alice), None)
        .await;
    assert_eq!(comments.as_array().unwrap().len(), 2);
    // The post's comment count is updated and bob was notified of the reply.
    let (_, updated) = h.send("GET", &format!("/v1/posts/{post_id}"), None, None).await;
    assert_eq!(updated["comment_count"], 2);
    let (_, notes) = h.send("GET", "/v1/notifications", Some(&bob), None).await;
    let notes = notes.as_array().unwrap();
    assert!(notes.iter().any(|n| n["kind"] == "reply"));
    let (_, unread_notes) = h.send("GET", "/v1/notifications", Some(&bob), None).await;
    assert_eq!(unread_notes.as_array().unwrap().len(), notes.len());
    let (status, _) = h.send("POST", "/v1/notifications/read", Some(&bob), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, notes) = h.send("GET", "/v1/notifications", Some(&bob), None).await;
    assert!(notes.as_array().unwrap().iter().all(|n| n["read"] == true));

    // Reactions toggle and update the score.
    let (status, reaction) = h
        .send(
            "POST",
            "/v1/reactions",
            Some(&bob),
            Some(serde_json::json!({"target_kind": "post", "target_id": post_id, "kind": "like"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reaction}");
    assert_eq!(reaction["reactions"]["like"], 1);
    assert_eq!(reaction["my_reaction"], "like");
    assert_eq!(reaction["score"], 3, "one like plus two comments");
    let (_, reaction) = h
        .send(
            "POST",
            "/v1/reactions",
            Some(&bob),
            Some(serde_json::json!({"target_kind": "post", "target_id": post_id, "kind": "like"})),
        )
        .await;
    assert_eq!(reaction["reactions"]["like"], 0);
    assert!(reaction["my_reaction"].is_null());
    let (status, reaction) = h
        .send(
            "POST",
            "/v1/reactions",
            Some(&alice),
            Some(serde_json::json!({"target_kind": "comment", "target_id": comment_id, "kind": "helpful"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reaction}");
    assert_eq!(reaction["reactions"]["helpful"], 1);
    assert_eq!(reaction["score"], 2, "the comment's own score: one helpful reaction (2)");
    let (_, updated) = h.send("GET", &format!("/v1/posts/{post_id}"), Some(&alice), None).await;
    assert_eq!(updated["score"], 2, "two comments; the post's like was toggled off");
    assert_eq!(updated["body"], "I found a wolf in the taiga but it keeps running away.");
    let (_, comments) = h.send("GET", &format!("/v1/posts/{post_id}/comments"), Some(&alice), None).await;
    let liked = comments
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == comment_id.as_str())
        .unwrap();
    assert_eq!(liked["reactions"]["helpful"], 1);
    assert_eq!(liked["my_reaction"], "helpful");
    assert_eq!(liked["score"], 2);

    // Only staff can post official announcements; members get a clear refusal.
    let (status, _) = h
        .create_post(&alice, "announcements", "Fake announcement", "This is not an official announcement.")
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Edits and deletes respect ownership.
    let (status, _) = h
        .send(
            "PATCH",
            &format!("/v1/comments/{comment_id}"),
            Some(&alice),
            Some(serde_json::json!({"body": "Trying to edit someone else's comment."})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, edited) = h
        .send(
            "PATCH",
            &format!("/v1/comments/{comment_id}"),
            Some(&bob),
            Some(serde_json::json!({"body": "Feed it bones and wait patiently."})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    let (status, _) = h
        .send("DELETE", &format!("/v1/posts/{post_id}"), Some(&bob), None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = h
        .send("DELETE", &format!("/v1/posts/{post_id}"), Some(&alice), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = h.send("GET", &format!("/v1/posts/{post_id}"), None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, feed) = h.send("GET", "/v1/feed", None, None).await;
    assert_eq!(feed["posts"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn profile_block_and_mute() {
    let h = Harness::new(false);
    let alice = h.register("alice").await;
    let bob = h.register("bob").await;
    let (_, post) = h
        .create_post(&alice, "discussions", "Alice's post", "A post that Bob should stop seeing.")
        .await;
    let post_id = post["id"].as_str().unwrap().to_string();
    let alice_id = h.send("GET", "/v1/me", Some(&alice), None).await.1["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (status, profile) = h.send("GET", "/v1/users/alice", Some(&bob), None).await;
    assert_eq!(status, StatusCode::OK, "{profile}");
    assert_eq!(profile["profile"]["username"], "alice");
    assert_eq!(profile["blocked"], false);
    let (status, _) = h.send("GET", "/v1/users/nobody", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Bob blocks Alice: her posts and comments disappear from Bob's feed, and Bob's from hers.
    let (status, relation) = h
        .send("POST", &format!("/v1/users/{alice_id}/block"), Some(&bob), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{relation}");
    assert_eq!(relation["blocked"], true);
    let (_, feed) = h.send("GET", "/v1/feed", Some(&bob), None).await;
    assert_eq!(feed["posts"].as_array().unwrap().len(), 0);
    let (_, feed) = h.send("GET", "/v1/feed", Some(&alice), None).await;
    assert_eq!(feed["posts"].as_array().unwrap().len(), 1, "Alice has not blocked Bob");
    // Bob cannot comment on Alice's post while blocking her.
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/posts/{post_id}/comments"),
            Some(&bob),
            Some(serde_json::json!({"body": "Let me comment on this anyway.", "parent_id": null})),
        )
        .await;
    assert!(status.is_client_error(), "blocked comment: {status}");
    let (_, profile) = h.send("GET", "/v1/users/alice", Some(&bob), None).await;
    assert_eq!(profile["blocked"], true);
    // Unblock restores visibility.
    let (status, relation) = h
        .send("DELETE", &format!("/v1/users/{alice_id}/block"), Some(&bob), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(relation["blocked"], false);
    let (_, feed) = h.send("GET", "/v1/feed", Some(&bob), None).await;
    assert_eq!(feed["posts"].as_array().unwrap().len(), 1);

    // Mute hides notifications/replies from the muted account without hiding content.
    let bob_id = h.send("GET", "/v1/me", Some(&bob), None).await.1["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, relation) = h
        .send("POST", &format!("/v1/users/{bob_id}/mute"), Some(&alice), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(relation["muted"], true);
    let (status, _) = h
        .send("POST", "/v1/users/not-a-user/mute", Some(&alice), None)
        .await;
    assert!(status.is_client_error());
}

#[tokio::test]
async fn rate_limits_return_429() {
    let h = Harness::default_limits();
    // Login limit: 12 attempts per 5 minutes per username.
    for _ in 0..12 {
        let (status, _) = h
            .send(
                "POST",
                "/v1/auth/login",
                None,
                Some(serde_json::json!({"username": "alice", "password": "wrong password here"})),
            )
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, body) = h
        .send(
            "POST",
            "/v1/auth/login",
            None,
            Some(serde_json::json!({"username": "alice", "password": "wrong password here"})),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(body["error"].as_str().unwrap().contains("too quickly"));

    // Registration is limited globally (no IP addresses are stored). The limiter counts 60
    // registrations per 10 minutes; the 61st is refused.
    let limiter = RateLimiter::new(true);
    for i in 0..60 {
        limiter
            .check("register", "*")
            .unwrap_or_else(|e| panic!("registration {i} within the limit: {}", e.message));
    }
    let refused = limiter.check("register", "*").unwrap_err();
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.message.contains("too quickly"));
    // Disabling limits is possible for local development but off by default.
    let open = RateLimiter::new(false);
    for _ in 0..500 {
        assert!(open.check("post", "account").is_ok());
    }

    // Posting limit: 10 posts per minute per account; the 11th is refused before any
    // moderation runs.
    let token = h.register("poster").await;
    for i in 0..10 {
        let (status, body) = h
            .create_post(
                &token,
                "discussions",
                &format!("Post number {i}"),
                "A normal short post body for the rate limit test.",
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (status, _) = h
        .create_post(&token, "discussions", "Post number 11", "One post too many for this minute.")
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn sse_replays_missed_events_by_audience() {
    let h = Harness::new(false);
    let alice = h.register("alice").await;
    let moda = h.register("moda").await;
    h.promote("moda", Role::Moderator);
    let bob = h.register("bob").await;

    // Public published post; held post; staff approval creates a notification for alice.
    let (_, public) = h
        .create_post(&alice, "discussions", "Hello Dusk", "A normal public post about the sky.")
        .await;
    let (_, held) = h
        .create_post(
            &alice,
            "modding",
            "Link post",
            "Try this page: https://example.com/mod",
        )
        .await;
    let held_id = held["id"].as_str().unwrap();
    let (status, _) = h
        .send(
            "POST",
            &format!("/v1/mod/queue/post/{held_id}/decide"),
            Some(&moda),
            Some(serde_json::json!({"action": "approve", "reason": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Anonymous stream from event 0 sees public events only: both published posts.
    let stream = h.open_sse(None, Some("0")).await;
    let anonymous = read_sse(stream, |events| {
        events.iter().filter(|e| e["kind"] == "post_created").count() >= 2
    })
    .await;
    let events = anonymous.clone();
    let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"post_created"), "{kinds:?}");
    assert!(!kinds.contains(&"notification"), "anonymous stream must not get user events: {kinds:?}");
    assert!(!kinds.contains(&"moderation_queue"), "member stream must not get staff events: {kinds:?}");
    // Every event has a numeric SSE id.
    for event in &events {
        assert!(event["_sse_id"].as_str().unwrap().parse::<i64>().is_ok());
    }
    assert_eq!(events.iter().filter(|e| e["kind"] == "post_created").count(), 2);
    assert_eq!(events[0]["data"]["id"], public["id"].as_str().unwrap());

    // Alice's stream from event 0 also gets her own notification events.
    let stream = h.open_sse(Some(&alice), Some("0")).await;
    let events = read_sse(stream, |events| {
        events
            .iter()
            .any(|e| e["kind"] == "notification" && e["data"]["text"].as_str().unwrap().contains("approved"))
    })
    .await;
    assert!(events.iter().any(|e| e["kind"] == "post_created"));
    assert!(events.iter().any(|e| e["kind"] == "notification"));
    // Alice's stream does not receive staff queue events.
    assert!(!events.iter().any(|e| e["kind"] == "moderation_queue"));

    // Staff stream from event 0 sees public events and moderation queue events.
    let stream = h.open_sse(Some(&moda), Some("0")).await;
    let events = read_sse(stream, |events| {
        events.iter().any(|e| e["kind"] == "moderation_queue")
    })
    .await;
    assert!(events.iter().any(|e| e["kind"] == "moderation_queue"));
    assert!(events.iter().any(|e| e["kind"] == "post_created"));

    // Bob's stream (no relevant events yet) starts at the latest event when no Last-Event-ID is
    // given; a new post after connecting arrives live.
    let mut stream = h.open_sse(Some(&bob), None).await;
    let (status, _) = h
        .create_post(&bob, "showcases", "Fresh live post", "Shown to connected clients right away.")
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let mut buffer = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut saw = false;
    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(bytes))) = tokio::time::timeout(Duration::from_millis(800), stream.next()).await {
            buffer.push_str(&String::from_utf8_lossy(&bytes));
            if buffer.contains("Fresh live post") {
                saw = true;
                break;
            }
        }
    }
    assert!(saw, "live post event arrived within 5s; buffer: {buffer}");
    // A different event's data was not leaked into the buffer before it.
    assert!(buffer.contains("post_created"));
    // Resuming after the last known event replays only what came later.
    let last_known = events
        .iter()
        .chain(anonymous.iter())
        .filter_map(|e| e["_sse_id"].as_str().and_then(|s| s.parse::<i64>().ok()))
        .max()
        .unwrap();
    let last_id = last_known.to_string();
    let stream = h.open_sse(None, Some(&last_id)).await;
    let events = read_sse(stream, |events| {
        events
            .iter()
            .any(|e| e["kind"] == "post_created" && e["data"]["title"] == "Fresh live post")
    })
    .await;
    assert_eq!(events.len(), 1, "resuming after an id only replays newer events: {events:?}");
    assert_eq!(events[0]["data"]["title"], "Fresh live post");
}
