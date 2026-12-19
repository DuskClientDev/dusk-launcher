//! Dusk Community's client for the launcher: settings, the HTTP calls the pages make, the live
//! event stream and the on-disk image cache. Every network call here is blocking and runs on a
//! worker thread (`community.rs`); the UI thread only reads the results it sends back.

use super::*;
use dusk_community::*;
use serde::de::DeserializeOwned;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the launcher keeps between runs: where the community server is, and the signed-in
/// session token. Stored under the launcher's data folder, readable only by the player on Unix.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Config {
    #[serde(default)]
    pub server_url: String,
    #[serde(default)]
    pub token: Option<String>,
}

fn dir() -> PathBuf {
    backend::data_dir().join("community")
}

fn config_path() -> PathBuf {
    dir().join("config.json")
}

/// `DUSK_COMMUNITY_URL` points the launcher at a server without changing what is saved.
pub(crate) fn env_url() -> Option<String> {
    std::env::var("DUSK_COMMUNITY_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
}

/// Reads the saved community settings. A missing or unreadable file is an unconfigured client.
pub(crate) fn load_config() -> Config {
    std::fs::read_to_string(config_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Writes the community settings, owner-only on Unix. The token is a session secret.
pub(crate) fn save_config(config: &Config) -> Result<(), String> {
    std::fs::create_dir_all(dir()).map_err(|e| format!("Can't create the community folder: {e}"))?;
    let path = config_path();
    let tmp = dir().join("config.json.tmp");
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&tmp)
        .map_err(|e| format!("Can't save community settings: {e}"))?;
    file.write_all(text.as_bytes())
        .and_then(|_| file.flush())
        .map_err(|e| format!("Can't save community settings: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("Can't save community settings: {e}"))
}

/// Checks a typed server address and returns its stored form (no trailing slash). Only plain
/// HTTP(S) origins with an optional base path are accepted, so the token never goes anywhere
/// unexpected.
pub(crate) fn normalise_url(input: &str) -> Result<String, String> {
    let input = input.trim().trim_end_matches('/');
    if input.is_empty() {
        return Err("Enter the community server address.".into());
    }
    let url = reqwest::Url::parse(input)
        .map_err(|_| "Start the address with http:// or https://.".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Use an http:// or https:// address.".into());
    }
    if url.host_str().is_none() {
        return Err("The address needs a host name.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Don't put a username or password in the address.".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("The address can't have a query or a #fragment.".into());
    }
    let mut base = format!(
        "{}://{}",
        url.scheme(),
        url.host_str().unwrap_or_default()
    );
    if let Some(port) = url.port() {
        base.push_str(&format!(":{port}"));
    }
    base.push_str(url.path().trim_end_matches('/'));
    Ok(base)
}

/// A failed request: the server's own message when it sent one, or why it could not be reached.
#[derive(Clone, Debug)]
pub(crate) struct ApiErr {
    pub status: u16,
    pub message: String,
}

impl ApiErr {
    pub(crate) fn offline(&self) -> bool {
        self.status == 0
    }
    pub(crate) fn session(&self) -> bool {
        self.status == 401
    }
}

impl std::fmt::Display for ApiErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn from_ureq(err: ureq::Error) -> ApiErr {
    match err {
        ureq::Error::Status(code, response) => {
            let message = response
                .into_json::<serde_json::Value>()
                .ok()
                .and_then(|v| {
                    v.get("error")
                        .and_then(|e| e.as_str())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| format!("The community server answered with an error ({code})."));
            ApiErr {
                status: code,
                message,
            }
        }
        ureq::Error::Transport(transport) => ApiErr {
            status: 0,
            message: format!("Can't reach the community server: {transport}"),
        },
    }
}

fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The community server, as configured for this session.
#[derive(Clone)]
pub(crate) struct Client {
    pub base: String,
    pub token: Option<String>,
    agent: ureq::Agent,
}

impl Client {
    pub(crate) fn new(base: &str, token: Option<String>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout(Duration::from_secs(30))
            .build();
        Client {
            base: base.trim_end_matches('/').to_string(),
            token,
            agent,
        }
    }

    fn request(&self, method: &str, path: &str) -> ureq::Request {
        let req = self.agent.request(method, &format!("{}{}", self.base, path));
        match &self.token {
            Some(token) => req.set("Authorization", &format!("Bearer {token}")),
            None => req,
        }
    }

    fn json<T: DeserializeOwned>(&self, method: &str, path: &str, body: Option<&impl serde::Serialize>) -> Result<T, ApiErr> {
        let call = |req: ureq::Request| match body {
            Some(body) => req.send_json(body),
            None => req.send_string(""),
        };
        let response = match method {
            "GET" | "DELETE" => self.request(method, path).call(),
            _ => call(self.request(method, path)),
        }
        .map_err(from_ureq)?;
        let status = response.status();
        response.into_json::<T>().map_err(|e| ApiErr {
            status,
            message: format!("The community server sent an answer the launcher could not read: {e}"),
        })
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiErr> {
        self.json::<T>("GET", path, Some(&()))
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: &impl serde::Serialize) -> Result<T, ApiErr> {
        self.json::<T>("POST", path, Some(body))
    }

    fn post_empty<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiErr> {
        self.json::<T>("POST", path, Some(&()))
    }

    pub(crate) fn health(&self) -> Result<Health, ApiErr> {
        self.get("/v1/health")
    }

    pub(crate) fn register(&self, username: &str, display_name: &str, password: &str) -> Result<Session, ApiErr> {
        #[derive(serde::Serialize)]
        struct Body<'a> {
            username: &'a str,
            display_name: &'a str,
            password: &'a str,
        }
        self.post("/v1/auth/register", &Body { username, display_name, password })
    }

    pub(crate) fn login(&self, username: &str, password: &str) -> Result<Session, ApiErr> {
        #[derive(serde::Serialize)]
        struct Body<'a> {
            username: &'a str,
            password: &'a str,
        }
        self.post("/v1/auth/login", &Body { username, password })
    }

    pub(crate) fn logout(&self) {
        let _ = self.post_empty::<serde_json::Value>("/v1/auth/logout");
    }

    pub(crate) fn me(&self) -> Result<Profile, ApiErr> {
        self.get("/v1/me")
    }

    pub(crate) fn update_me(&self, display_name: Option<&str>, bio: Option<&str>) -> Result<Profile, ApiErr> {
        #[derive(serde::Serialize)]
        struct Body<'a> {
            display_name: Option<&'a str>,
            bio: Option<&'a str>,
        }
        self.json::<Profile>("PATCH", "/v1/me", Some(&Body { display_name, bio }))
    }

    pub(crate) fn feed(&self, query: &FeedQuery) -> Result<FeedPage, ApiErr> {
        let mut path = format!("/v1/feed?sort={}&limit={}", match query.sort {
            Sort::Newest => "newest",
            Sort::Popular => "popular",
        }, query.limit);
        if let Some(category) = query.category {
            path.push_str(&format!("&category={}", category.slug()));
        }
        if !query.q.trim().is_empty() {
            path.push_str(&format!("&q={}", encode(query.q.trim())));
        }
        if let Some(cursor) = &query.cursor {
            path.push_str(&format!("&cursor={}", encode(cursor)));
        }
        self.get(&path)
    }

    pub(crate) fn get_post(&self, id: &str) -> Result<PostView, ApiErr> {
        self.get(&format!("/v1/posts/{}", encode(id)))
    }

    pub(crate) fn create_post(&self, draft: &PostDraft) -> Result<PostView, ApiErr> {
        self.post("/v1/posts", draft)
    }

    pub(crate) fn edit_post(&self, id: &str, edit: &PostEdit) -> Result<PostView, ApiErr> {
        self.json::<PostView>("PATCH", &format!("/v1/posts/{}", encode(id)), Some(edit))
    }

    pub(crate) fn delete_post(&self, id: &str) -> Result<(), ApiErr> {
        self.json::<serde_json::Value>("DELETE", &format!("/v1/posts/{}", encode(id)), Some(&()))
            .map(|_| ())
    }

    pub(crate) fn comments(&self, post_id: &str) -> Result<Vec<CommentView>, ApiErr> {
        self.get(&format!("/v1/posts/{}/comments", encode(post_id)))
    }

    pub(crate) fn create_comment(&self, post_id: &str, draft: &CommentDraft) -> Result<CommentView, ApiErr> {
        self.post(&format!("/v1/posts/{}/comments", encode(post_id)), draft)
    }

    pub(crate) fn edit_comment(&self, id: &str, body: &str) -> Result<CommentView, ApiErr> {
        #[derive(serde::Serialize)]
        struct Body<'a> {
            body: &'a str,
        }
        self.json::<CommentView>("PATCH", &format!("/v1/comments/{}", encode(id)), Some(&Body { body }))
    }

    pub(crate) fn delete_comment(&self, id: &str) -> Result<(), ApiErr> {
        self.json::<serde_json::Value>("DELETE", &format!("/v1/comments/{}", encode(id)), Some(&()))
            .map(|_| ())
    }

    pub(crate) fn react(&self, target_kind: TargetKind, target_id: &str, kind: ReactionKind) -> Result<ReactionResult, ApiErr> {
        #[derive(serde::Serialize)]
        struct Body<'a> {
            target_kind: TargetKind,
            target_id: &'a str,
            kind: ReactionKind,
        }
        self.post("/v1/reactions", &Body { target_kind, target_id, kind })
    }

    pub(crate) fn upload(&self, bytes: &[u8]) -> Result<Attachment, ApiErr> {
        let response = self
            .request("POST", "/v1/uploads")
            .set("Content-Type", "image/png")
            .send_bytes(bytes)
            .map_err(from_ureq)?;
        response.into_json::<Attachment>().map_err(|e| ApiErr {
            status: 0,
            message: format!("The upload answer could not be read: {e}"),
        })
    }

    pub(crate) fn attachment_bytes(&self, id: &str) -> Result<Vec<u8>, ApiErr> {
        if !is_attachment_id(id) {
            return Err(ApiErr { status: 400, message: "Invalid image id.".into() });
        }
        let response = self.request("GET", &format!("/v1/attachments/{id}")).call().map_err(from_ureq)?;
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take((32 * 1024 * 1024) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| ApiErr { status: 0, message: format!("The image could not be read: {e}") })?;
        Ok(bytes)
    }

    pub(crate) fn profile(&self, username: &str) -> Result<ProfileView, ApiErr> {
        self.get(&format!("/v1/users/{}", encode(username)))
    }

    pub(crate) fn set_block(&self, id: &str, on: bool) -> Result<Relation, ApiErr> {
        let path = format!("/v1/users/{}/block", encode(id));
        if on {
            self.post_empty(&path)
        } else {
            self.json::<Relation>("DELETE", &path, Some(&()))
        }
    }

    pub(crate) fn set_mute(&self, id: &str, on: bool) -> Result<Relation, ApiErr> {
        let path = format!("/v1/users/{}/mute", encode(id));
        if on {
            self.post_empty(&path)
        } else {
            self.json::<Relation>("DELETE", &path, Some(&()))
        }
    }

    pub(crate) fn file_report(&self, draft: &ReportDraft) -> Result<ReportAck, ApiErr> {
        self.post("/v1/reports", draft)
    }

    pub(crate) fn my_reports(&self) -> Result<Vec<MyReport>, ApiErr> {
        self.get("/v1/reports/mine")
    }

    pub(crate) fn notifications(&self) -> Result<Vec<Notification>, ApiErr> {
        self.get("/v1/notifications")
    }

    pub(crate) fn mark_notifications_read(&self) -> Result<(), ApiErr> {
        self.post_empty::<serde_json::Value>("/v1/notifications/read").map(|_| ())
    }

    pub(crate) fn my_actions(&self) -> Result<Vec<MyAction>, ApiErr> {
        self.get("/v1/actions/mine")
    }

    pub(crate) fn file_appeal(&self, draft: &AppealDraft) -> Result<AppealView, ApiErr> {
        self.post("/v1/appeals", draft)
    }

    pub(crate) fn my_appeals(&self) -> Result<Vec<AppealView>, ApiErr> {
        self.get("/v1/appeals/mine")
    }

    // ---- moderation interface ----------------------------------------------------------------

    pub(crate) fn mod_overview(&self) -> Result<ModOverview, ApiErr> {
        self.get("/v1/mod/overview")
    }

    pub(crate) fn mod_queue(&self) -> Result<Vec<QueueItem>, ApiErr> {
        self.get("/v1/mod/queue")
    }

    pub(crate) fn decide_queue(&self, kind: TargetKind, id: &str, action: &str, reason: &str) -> Result<(), ApiErr> {
        #[derive(serde::Serialize)]
        struct Body<'a> {
            action: &'a str,
            reason: &'a str,
        }
        let slug = match kind {
            TargetKind::Post => "post",
            TargetKind::Comment => "comment",
            TargetKind::Profile => "profile",
        };
        self.post::<serde_json::Value>(
            &format!("/v1/mod/queue/{slug}/{}/decide", encode(id)),
            &Body { action, reason },
        )
        .map(|_| ())
    }

    pub(crate) fn mod_reports(&self, all: bool) -> Result<Vec<ModReport>, ApiErr> {
        self.get(&format!("/v1/mod/reports{}", if all { "?all=1" } else { "" }))
    }

    pub(crate) fn claim_report(&self, id: &str) -> Result<(), ApiErr> {
        self.post_empty::<serde_json::Value>(&format!("/v1/mod/reports/{}/claim", encode(id)))
            .map(|_| ())
    }

    pub(crate) fn resolve_report(&self, id: &str, body: &ResolveReport) -> Result<ReportAck, ApiErr> {
        self.post(&format!("/v1/mod/reports/{}/resolve", encode(id)), body)
    }

    pub(crate) fn mod_users(&self, q: &str) -> Result<Vec<ModUser>, ApiErr> {
        if q.trim().is_empty() {
            self.get("/v1/mod/users")
        } else {
            self.get(&format!("/v1/mod/users?q={}", encode(q.trim())))
        }
    }

    pub(crate) fn user_action(&self, user_id: &str, body: &UserAction) -> Result<ModUser, ApiErr> {
        self.post(&format!("/v1/mod/users/{}/action", encode(user_id)), body)
    }

    pub(crate) fn reverse_action(&self, action_id: &str, reason: &str) -> Result<(), ApiErr> {
        #[derive(serde::Serialize)]
        struct Body<'a> {
            reason: &'a str,
        }
        self.post::<serde_json::Value>(&format!("/v1/mod/actions/{}/reverse", encode(action_id)), &Body { reason })
            .map(|_| ())
    }

    pub(crate) fn mod_appeals(&self) -> Result<Vec<AppealView>, ApiErr> {
        self.get("/v1/mod/appeals")
    }

    pub(crate) fn claim_appeal(&self, id: &str) -> Result<AppealView, ApiErr> {
        self.post_empty(&format!("/v1/mod/appeals/{}/claim", encode(id)))
    }

    pub(crate) fn decide_appeal(&self, id: &str, body: &AppealDecision) -> Result<AppealView, ApiErr> {
        self.post(&format!("/v1/mod/appeals/{}/decide", encode(id)), body)
    }

    pub(crate) fn audit(&self, limit: usize) -> Result<Vec<AuditEntry>, ApiErr> {
        self.get(&format!("/v1/mod/audit?limit={limit}"))
    }

    pub(crate) fn verify_audit(&self) -> Result<AuditVerification, ApiErr> {
        self.get("/v1/mod/audit/verify")
    }

    pub(crate) fn evidence_list(&self) -> Result<Vec<EvidenceEntry>, ApiErr> {
        self.get("/v1/mod/evidence")
    }

    pub(crate) fn evidence_get(&self, id: &str) -> Result<serde_json::Value, ApiErr> {
        self.get(&format!("/v1/mod/evidence/{}", encode(id)))
    }

    pub(crate) fn set_role(&self, username: &str, role: Role) -> Result<Profile, ApiErr> {
        #[derive(serde::Serialize)]
        struct Body<'a> {
            username: &'a str,
            role: Role,
        }
        self.post("/v1/admin/roles", &Body { username, role })
    }

    pub(crate) fn spawn_events(
        &self,
        stop: Arc<AtomicBool>,
        last_id: Arc<Mutex<Option<i64>>>,
        sink: impl Fn(SseSignal) + Send + 'static,
    ) {
        let base = self.base.clone();
        let token = self.token.clone();
        std::thread::spawn(move || {
            let agent = ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(8))
                .timeout_read(Duration::from_secs(45))
                .build();
            while !stop.load(Ordering::SeqCst) {
                let mut req = agent
                    .get(&format!("{base}/v1/events"))
                    .set("Accept", "text/event-stream");
                if let Some(token) = &token {
                    req = req.set("Authorization", &format!("Bearer {token}"));
                }
                if let Some(id) = *last_id.lock().unwrap_or_else(|e| e.into_inner()) {
                    req = req.set("Last-Event-ID", &id.to_string());
                }
                match req.call() {
                    Ok(response) => {
                        sink(SseSignal::Connected);
                        let reader = BufReader::new(response.into_reader());
                        let mut id: Option<i64> = None;
                        let mut data = String::new();
                        let mut ended = false;
                        for line in reader.lines() {
                            if stop.load(Ordering::SeqCst) {
                                return;
                            }
                            let Ok(line) = line else {
                                ended = true;
                                break;
                            };
                            let line = line.trim_end_matches('\r');
                            if line.is_empty() {
                                if !data.is_empty() {
                                    if let Ok(event) = serde_json::from_str::<LiveEvent>(&data) {
                                        if let Some(id) = id.take() {
                                            *last_id.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
                                        }
                                        sink(SseSignal::Event(Box::new(event)));
                                    }
                                    data.clear();
                                }
                                id = None;
                            } else if let Some(rest) = line.strip_prefix("id:") {
                                id = rest.trim().parse::<i64>().ok();
                            } else if let Some(rest) = line.strip_prefix("data:") {
                                if !data.is_empty() {
                                    data.push('\n');
                                }
                                data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                            }
                        }
                        if !stop.load(Ordering::SeqCst) && ended {
                            sink(SseSignal::Disconnected("Live updates stopped. Reconnecting…".into()));
                        }
                    }
                    Err(ureq::Error::Status(code, _)) => {
                        if !stop.load(Ordering::SeqCst) {
                            sink(SseSignal::Disconnected(format!("Live updates were refused ({code}). Reconnecting…")));
                        }
                    }
                    Err(ureq::Error::Transport(err)) => {
                        if !stop.load(Ordering::SeqCst) {
                            sink(SseSignal::Disconnected(format!("Live updates are offline: {err}. Reconnecting…")));
                        }
                    }
                }
                for _ in 0..20 {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        });
    }
}

/// What the live event thread sends back.
pub(crate) enum SseSignal {
    Connected,
    Event(Box<LiveEvent>),
    Disconnected(String),
}

/// Attachment ids are 32 hex characters; anything else is refused before it can name a file.
pub(crate) fn is_attachment_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn cache_dir() -> PathBuf {
    dir().join("attachments")
}

/// The on-disk preview for an attachment, if it was already fetched.
pub(crate) fn cached_attachment(id: &str) -> Option<PathBuf> {
    if !is_attachment_id(id) {
        return None;
    }
    let path = cache_dir().join(format!("{id}.png"));
    path.is_file().then_some(path)
}

/// Saves a downscaled PNG preview for a fetched attachment, so the UI never decodes a
/// multi-megapixel upload at full size. Runs on a worker thread.
pub(crate) fn save_attachment_preview(id: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    if !is_attachment_id(id) {
        return Err("Invalid image id.".into());
    }
    std::fs::create_dir_all(cache_dir()).map_err(|e| format!("Can't save the image preview: {e}"))?;
    const MAX_SIDE: u32 = 960;
    let image = image::load_from_memory(bytes).map_err(|_| "The image could not be read.".to_string())?;
    let preview = if image.width() > MAX_SIDE || image.height() > MAX_SIDE {
        image.thumbnail(MAX_SIDE, MAX_SIDE)
    } else {
        image
    };
    let path = cache_dir().join(format!("{id}.png"));
    preview
        .save_with_format(&path, image::ImageFormat::Png)
        .map_err(|e| format!("Can't save the image preview: {e}"))?;
    Ok(path)
}
