//! The community server's SQLite store: accounts, sessions, audit chain, events, uploads and the
//! schema migrations. Content and moderation live in child modules and share these helpers.
//!
//! No IP address, user agent, email or private message is stored anywhere. The database is
//! opened by the server process only; uploads live in a directory beside it that is never served
//! as static files.

use crate::model::*;
use crate::upload::process_image;
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::SaltString,
};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};

mod content;
mod moderation;

/// Everything a store operation can fail with. Messages are safe to show to the caller except
/// [`StoreError::Internal`], which the server replaces with a generic error.
#[derive(Clone, Debug)]
pub enum StoreError {
    Invalid(String),
    Unauthorized(String),
    Forbidden(String),
    NotFound(String),
    Conflict(String),
    RateLimited(String),
    Internal(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Invalid(m)
            | StoreError::Unauthorized(m)
            | StoreError::Forbidden(m)
            | StoreError::NotFound(m)
            | StoreError::Conflict(m)
            | StoreError::RateLimited(m) => f.write_str(m),
            StoreError::Internal(m) => write!(f, "internal error: {m}"),
        }
    }
}
impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Internal(e.to_string())
    }
}
pub type StoreResult<T> = Result<T, StoreError>;

/// A signed-in account as the store and server see it. Private fields (the password hash) are
/// never returned by an API.
#[derive(Clone, Debug)]
pub struct User {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub created_at: i64,
    pub trust: TrustLevel,
    pub role: Role,
    pub status: AccountStatus,
    pub restriction_action: Option<String>,
    pub restriction_reason: String,
    pub restriction_until: Option<i64>,
    pub restriction_at: Option<i64>,
    pub bio: String,
    pub avatar_seed: String,
    #[allow(dead_code)]
    password_hash: String,
}

impl User {
    pub fn author(&self) -> Author {
        Author {
            id: self.id.clone(),
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            trust: self.trust,
            role: self.role,
        }
    }

    pub fn restriction(&self) -> Option<Restriction> {
        let action = match self.restriction_action.as_deref() {
            Some("warn") => AccountRestriction::Warn,
            Some("suspend") => AccountRestriction::Suspend,
            Some("ban") => AccountRestriction::Ban,
            _ => return None,
        };
        Some(Restriction {
            action,
            reason: self.restriction_reason.clone(),
            expires_at: self.restriction_until,
            created_at: self.restriction_at.unwrap_or(self.created_at),
        })
    }
}

/// The persistent store. Queue-style access (a mutex around one SQLite connection) is enough for
/// a community service of this size; heavy operations are called from blocking worker threads
/// by the server.
pub struct Store {
    conn: Mutex<Connection>,
    data_dir: PathBuf,
    uploads_dir: PathBuf,
    blocked_hashes: Vec<String>,
    started: Instant,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

const MIGRATIONS: &[(i64, &str, &str)] = &[(
    1,
    "community schema",
    r#"
CREATE TABLE users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    trust TEXT NOT NULL DEFAULT 'new',
    role TEXT NOT NULL DEFAULT 'user',
    status TEXT NOT NULL DEFAULT 'active',
    restriction_action TEXT,
    restriction_reason TEXT NOT NULL DEFAULT '',
    restriction_until INTEGER,
    restriction_at INTEGER,
    bio TEXT NOT NULL DEFAULT '',
    avatar_seed TEXT NOT NULL
);
CREATE INDEX users_role ON users(role);
CREATE INDEX users_trust ON users(trust);

CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);
CREATE INDEX sessions_user ON sessions(user_id);

CREATE TABLE uploads (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES users(id),
    sha256 TEXT NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending',
    created_at INTEGER NOT NULL,
    reviewed_by TEXT REFERENCES users(id),
    reviewed_at INTEGER
);
CREATE INDEX uploads_state ON uploads(state);
CREATE INDEX uploads_owner ON uploads(owner_id);

CREATE TABLE posts (
    id TEXT PRIMARY KEY,
    author_id TEXT NOT NULL REFERENCES users(id),
    category TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    state TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    edited_at INTEGER,
    score INTEGER NOT NULL DEFAULT 0,
    reaction_like INTEGER NOT NULL DEFAULT 0,
    reaction_helpful INTEGER NOT NULL DEFAULT 0,
    comment_count INTEGER NOT NULL DEFAULT 0,
    pinned INTEGER NOT NULL DEFAULT 0,
    locked INTEGER NOT NULL DEFAULT 0,
    attachment_id TEXT REFERENCES uploads(id),
    server_json TEXT,
    lfg_json TEXT,
    verdict_json TEXT NOT NULL,
    outcome TEXT NOT NULL,
    public_reason TEXT,
    urgent INTEGER NOT NULL DEFAULT 0,
    evidence_hold INTEGER NOT NULL DEFAULT 0,
    deleted_at INTEGER
);
CREATE INDEX posts_feed ON posts(state, created_at DESC, id DESC);
CREATE INDEX posts_author ON posts(author_id, created_at DESC);
CREATE INDEX posts_pending ON posts(state, urgent DESC, created_at);
CREATE INDEX posts_hot ON posts(state, score, comment_count, created_at DESC);

CREATE TABLE comments (
    id TEXT PRIMARY KEY,
    post_id TEXT NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
    author_id TEXT NOT NULL REFERENCES users(id),
    parent_id TEXT REFERENCES comments(id) ON DELETE SET NULL,
    body TEXT NOT NULL,
    state TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    score INTEGER NOT NULL DEFAULT 0,
    reaction_like INTEGER NOT NULL DEFAULT 0,
    reaction_helpful INTEGER NOT NULL DEFAULT 0,
    verdict_json TEXT NOT NULL,
    outcome TEXT NOT NULL,
    public_reason TEXT,
    urgent INTEGER NOT NULL DEFAULT 0,
    evidence_hold INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX comments_post ON comments(post_id, created_at, id);
CREATE INDEX comments_author ON comments(author_id, created_at DESC);
CREATE INDEX comments_pending ON comments(state, urgent DESC, created_at);

CREATE TABLE reactions (
    target_kind TEXT NOT NULL,
    target_id TEXT NOT NULL,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (target_kind, target_id, user_id)
);
CREATE INDEX reactions_user ON reactions(user_id);

CREATE TABLE reports (
    id TEXT PRIMARY KEY,
    reporter_id TEXT NOT NULL REFERENCES users(id),
    target_kind TEXT NOT NULL,
    target_id TEXT NOT NULL,
    target_author_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    details TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'received',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    assigned_to TEXT REFERENCES users(id),
    resolver_id TEXT REFERENCES users(id),
    resolution TEXT,
    public_resolution TEXT NOT NULL DEFAULT '',
    urgent INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX reports_status ON reports(status, urgent DESC, created_at);
CREATE INDEX reports_target ON reports(target_kind, target_id);
CREATE INDEX reports_reporter ON reports(reporter_id, created_at DESC);

CREATE TABLE moderation_actions (
    id TEXT PRIMARY KEY,
    moderator_id TEXT REFERENCES users(id),
    moderator_name TEXT NOT NULL,
    target_user_id TEXT REFERENCES users(id),
    target_kind TEXT,
    target_id TEXT,
    action TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER,
    reversed INTEGER NOT NULL DEFAULT 0,
    reversed_by TEXT REFERENCES users(id),
    reversed_at INTEGER,
    report_id TEXT REFERENCES reports(id)
);
CREATE INDEX moderation_actions_user ON moderation_actions(target_user_id, created_at DESC);
CREATE INDEX moderation_actions_target ON moderation_actions(target_kind, target_id);

CREATE TABLE appeals (
    id TEXT PRIMARY KEY,
    action_id TEXT NOT NULL UNIQUE REFERENCES moderation_actions(id),
    user_id TEXT NOT NULL REFERENCES users(id),
    body TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'open',
    created_at INTEGER NOT NULL,
    decided_by TEXT REFERENCES users(id),
    decision TEXT,
    explanation TEXT,
    decided_at INTEGER
);
CREATE INDEX appeals_status ON appeals(status, created_at);

CREATE TABLE notifications (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    post_id TEXT,
    created_at INTEGER NOT NULL,
    read_at INTEGER
);
CREATE INDEX notifications_user ON notifications(user_id, created_at DESC);

CREATE TABLE blocks (
    blocker_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blocked_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (blocker_id, blocked_id)
);
CREATE TABLE mutes (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    muted_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, muted_id)
);

CREATE TABLE audit_log (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    actor_id TEXT NOT NULL,
    actor_name TEXT NOT NULL,
    action TEXT NOT NULL,
    subject TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    hash TEXT NOT NULL,
    action_id TEXT
);
CREATE INDEX audit_log_created ON audit_log(created_at DESC);
CREATE TRIGGER audit_log_no_update BEFORE UPDATE ON audit_log
BEGIN SELECT RAISE(ABORT, 'audit log is append-only'); END;
CREATE TRIGGER audit_log_no_delete BEFORE DELETE ON audit_log
BEGIN SELECT RAISE(ABORT, 'audit log is append-only'); END;

CREATE TABLE safety_evidence (
    id TEXT PRIMARY KEY,
    target_kind TEXT NOT NULL,
    target_id TEXT NOT NULL,
    snapshot TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    legal_hold INTEGER NOT NULL DEFAULT 1,
    hold_reason TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    created_by TEXT
);
CREATE INDEX safety_evidence_target ON safety_evidence(target_kind, target_id);

CREATE TABLE events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    audience TEXT NOT NULL,
    payload TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX events_audience ON events(audience, id);
"#,
)];

impl Store {
    /// Opens (and creates, migrating if needed) the store in `data_dir`. Uploads go in
    /// `data_dir/uploads`, which must never be served as a static directory.
    pub fn open(data_dir: impl AsRef<Path>, blocked_hashes: Vec<String>) -> StoreResult<Self> {
        let data_dir = data_dir.as_ref().to_path_buf();
        let uploads_dir = data_dir.join("uploads");
        fs::create_dir_all(&uploads_dir)
            .map_err(|e| StoreError::Internal(format!("data folder: {e}")))?;
        let db_path = data_dir.join("community.sqlite3");
        let conn = Connection::open(&db_path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000; PRAGMA secure_delete = ON;",
        )?;
        let mut store = Store {
            conn: Mutex::new(conn),
            data_dir,
            uploads_dir,
            blocked_hashes: blocked_hashes
                .into_iter()
                .map(|h| h.trim().to_ascii_lowercase())
                .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
                .collect(),
            started: Instant::now(),
            wake: Mutex::new(None),
        };
        store.migrate()?;
        Ok(store)
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Called by the server so an SSE stream wakes as soon as a request writes an event.
    pub fn set_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        *self.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake);
    }

    pub(crate) fn wake(&self) {
        let wake = self.wake.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn migrate(&mut self) -> StoreResult<()> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL);",
        )?;
        for &(version, name, sql) in MIGRATIONS {
            let applied: Option<i64> = conn
                .query_row(
                    "SELECT version FROM schema_migrations WHERE version = ?1",
                    params![version],
                    |r| r.get(0),
                )
                .optional()?;
            if applied.is_some() {
                continue;
            }
            conn.execute_batch("BEGIN IMMEDIATE")?;
            let result = (|| -> StoreResult<()> {
                conn.execute_batch(sql)?;
                conn.execute(
                    "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                    params![version, name, now_ms()],
                )?;
                Ok(())
            })();
            match result {
                Ok(()) => conn.execute_batch("COMMIT")?,
                Err(e) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    pub fn blocked_hashes(&self) -> &[String] {
        &self.blocked_hashes
    }

    /// The public health card. `moderation` is true: this service always runs the classifier.
    pub fn health(&self, registrations: bool) -> Health {
        Health {
            ok: true,
            version: VERSION.to_string(),
            moderation: true,
            registrations,
            time: now_ms(),
            uptime_secs: self.started.elapsed().as_secs(),
        }
    }

    pub fn db_bytes(&self) -> u64 {
        let mut total = 0;
        for name in ["community.sqlite3", "community.sqlite3-wal"] {
            if let Ok(meta) = fs::metadata(self.data_dir.join(name)) {
                total += meta.len();
            }
        }
        total
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    // ---- accounts -------------------------------------------------------------------------

    /// Creates an account. The caller (the server) has already checked that registrations are
    /// open and applied its rate limit.
    pub fn register(&self, username: &str, display_name: &str, password: &str) -> StoreResult<Session> {
        let username = validate_username(username).map_err(StoreError::Invalid)?;
        let display_name = validate_display_name(display_name, false).map_err(StoreError::Invalid)?;
        validate_password(password).map_err(StoreError::Invalid)?;
        let password_hash = hash_password(password)?;
        let conn = self.conn();
        let id = new_id();
        let now = now_ms();
        let avatar_seed = random_hex(8);
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM users WHERE username = ?1",
                params![username],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Err(StoreError::Conflict("That username is taken.".into()));
        }
        conn.execute(
            "INSERT INTO users (id, username, display_name, password_hash, created_at, trust, role, status, bio, avatar_seed)
             VALUES (?1, ?2, ?3, ?4, ?5, 'new', 'user', 'active', '', ?6)",
            params![id, username, display_name, password_hash, now, avatar_seed],
        )?;
        append_audit(&conn, &id, &username, "account_created", &format!("user:{id}"), "", None)?;
        let user = load_user_by_id(&conn, &id)?.ok_or_else(|| StoreError::Internal("new user missing".into()))?;
        let token = create_session(&conn, &id, now)?;
        drop(conn);
        self.wake();
        Ok(Session {
            token,
            user: user.profile(0),
        })
    }

    /// Signs in. Every failure says the same thing, so a username cannot be probed.
    pub fn login(&self, username: &str, password: &str) -> StoreResult<Session> {
        let username = normalize_username(username);
        let conn = self.conn();
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT id, password_hash FROM users WHERE username = ?1",
                params![username],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((id, hash)) = row else {
            return Err(StoreError::Unauthorized("Wrong username or password.".into()));
        };
        if !verify_password(password, &hash) {
            return Err(StoreError::Unauthorized("Wrong username or password.".into()));
        }
        let mut user = load_user_by_id(&conn, &id)?
            .ok_or_else(|| StoreError::Unauthorized("Wrong username or password.".into()))?;
        refresh_status(&conn, &mut user, now_ms())?;
        let post_count = count_user_posts(&conn, &id)?;
        let token = create_session(&conn, &id, now_ms())?;
        drop(conn);
        Ok(Session {
            token,
            user: user.profile(post_count),
        })
    }

    /// The account behind a bearer token, or Unauthorized. Expired sessions are deleted.
    pub fn user_for_token(&self, token: &str) -> StoreResult<User> {
        let token = token.trim();
        if token.len() < 32 {
            return Err(StoreError::Unauthorized("Sign in to continue.".into()));
        }
        let hash = token_hash(token);
        let conn = self.conn();
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT user_id, expires_at FROM sessions WHERE token_hash = ?1",
                params![hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((user_id, expires_at)) = row else {
            return Err(StoreError::Unauthorized("Sign in to continue.".into()));
        };
        let now = now_ms();
        if expires_at <= now {
            conn.execute("DELETE FROM sessions WHERE token_hash = ?1", params![hash])?;
            return Err(StoreError::Unauthorized("Your session expired. Sign in again.".into()));
        }
        let mut user = load_user_by_id(&conn, &user_id)?
            .ok_or_else(|| StoreError::Unauthorized("Sign in to continue.".into()))?;
        refresh_status(&conn, &mut user, now)?;
        Ok(user)
    }

    pub fn logout(&self, token: &str) -> StoreResult<()> {
        let hash = token_hash(token.trim());
        self.conn()
            .execute("DELETE FROM sessions WHERE token_hash = ?1", params![hash])?;
        Ok(())
    }

    /// The signed-in account's full profile.
    pub fn me(&self, user: &User) -> StoreResult<Profile> {
        let conn = self.conn();
        let count = count_user_posts(&conn, &user.id)?;
        let mut user = user.clone();
        refresh_status(&conn, &mut user, now_ms())?;
        Ok(user.profile(count))
    }

    /// Promotes New accounts that have been around a week, posted three published posts and had
    /// no moderation action in thirty days. Called by the server's periodic maintenance.
    pub fn promote_trust(&self) -> StoreResult<u32> {
        let mut conn = self.conn();
        let now = now_ms();
        let mut promoted = 0;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "SELECT id, username, created_at FROM users
                 WHERE trust = 'new' AND role = 'user' AND status = 'active' AND created_at <= ?1",
            )?;
            let candidates: Vec<(String, String, i64)> = stmt
                .query_map(params![now - 7 * DAY_MS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);
            for (id, _username, created_at) in candidates {
                let posts: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM posts WHERE author_id = ?1 AND state = 'published'",
                    params![id],
                    |r| r.get(0),
                )?;
                let recent_actions: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM moderation_actions
                     WHERE target_user_id = ?1 AND created_at > ?2
                       AND action IN ('warn','suspend','ban')",
                    params![id, now - 30 * DAY_MS],
                    |r| r.get(0),
                )?;
                if posts >= 3 && recent_actions == 0 && created_at <= now - 7 * DAY_MS {
                    tx.execute(
                        "UPDATE users SET trust = 'established' WHERE id = ?1 AND trust = 'new'",
                        params![id],
                    )?;
                    append_audit(
                        &tx,
                        "system",
                        "Dusk Community",
                        "trust_promoted",
                        &format!("user:{id}"),
                        "account age, published posts and a clean moderation record",
                        None,
                    )?;
                    notify(
                        &tx,
                        &id,
                        NotificationKind::Moderation,
                        "Your account is now Established. Thanks for taking part.",
                        None,
                    )?;
                    promoted += 1;
                }
            }
        }
        tx.commit()?;
        drop(conn);
        if promoted > 0 {
            self.wake();
        }
        Ok(promoted)
    }

    /// Sets a role under administrator authority. Guards the last administrator and forbids an
    /// administrator demoting themself.
    pub fn set_role(&self, actor: &User, username: &str, role: Role) -> StoreResult<Profile> {
        if !actor.role.is_admin() {
            return Err(StoreError::Forbidden(
                "Only an administrator can change roles.".into(),
            ));
        }
        if username.eq_ignore_ascii_case(&actor.username) && role != Role::Administrator {
            return Err(StoreError::Forbidden(
                "You cannot remove your own administrator role.".into(),
            ));
        }
        let conn = self.conn();
        let profile = apply_role(
            &conn,
            actor.id.as_str(),
            &actor.username,
            username,
            role,
            "role changed by an administrator",
        )?;
        drop(conn);
        self.wake();
        Ok(profile)
    }

    /// The command-line bootstrap path: grants a role with no signed-in actor. The audit entry
    /// names the local operator.
    pub fn grant_role(&self, username: &str, role: Role) -> StoreResult<Profile> {
        let conn = self.conn();
        let profile = apply_role(
            &conn,
            "local",
            "Local operator",
            username,
            role,
            "granted from the server command line",
        )?;
        drop(conn);
        Ok(profile)
    }

    // ---- events, notifications and maintenance ---------------------------------------------

    pub(crate) fn enqueue_event(
        conn: &Connection,
        audience: &str,
        event: &LiveEvent,
    ) -> StoreResult<()> {
        let value = serde_json::to_value(event).map_err(|e| StoreError::Internal(e.to_string()))?;
        let kind = value
            .get("kind")
            .and_then(|k| k.as_str())
            .unwrap_or("event")
            .to_string();
        conn.execute(
            "INSERT INTO events (kind, audience, payload, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![kind, audience, value.to_string(), now_ms()],
        )?;
        Ok(())
    }

    /// Events after `after_id` visible to the audience (public, this user, staff when asked).
    pub(crate) fn events_after(
        conn: &Connection,
        after_id: i64,
        user_id: &str,
        staff: bool,
        limit: usize,
    ) -> StoreResult<Vec<(i64, LiveEvent)>> {
        let user_audience = format!("user:{user_id}");
        let mut stmt = conn.prepare(
            "SELECT id, payload FROM events
             WHERE id > ?1 AND (audience = 'public' OR audience = ?2 OR (?3 AND audience = 'staff'))
             ORDER BY id ASC LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![after_id, user_audience, i64::from(staff), limit as i64],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )?;
        let mut out = Vec::new();
        for row in rows {
            let (id, payload) = row?;
            if let Ok(event) = serde_json::from_str::<LiveEvent>(&payload) {
                out.push((id, event));
            }
        }
        Ok(out)
    }

    pub fn events_after_for(
        &self,
        after_id: i64,
        user: &User,
        limit: usize,
    ) -> StoreResult<Vec<(i64, LiveEvent)>> {
        let conn = self.conn();
        Self::events_after(&conn, after_id, &user.id, user.role.is_staff(), limit)
    }

    pub fn latest_event_id(&self) -> StoreResult<i64> {
        let conn = self.conn();
        Ok(conn.query_row("SELECT COALESCE(MAX(id), 0) FROM events", [], |r| r.get(0))?)
    }

    pub fn notifications(&self, user: &User) -> StoreResult<Vec<Notification>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, kind, text, post_id, created_at, read_at FROM notifications
             WHERE user_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 100",
        )?;
        let rows = stmt.query_map(params![user.id], |r| {
            let kind: String = r.get(1)?;
            let read_at: Option<i64> = r.get(5)?;
            Ok(Notification {
                id: r.get(0)?,
                kind: notification_kind(&kind),
                text: r.get(2)?,
                post_id: r.get(3)?,
                created_at: r.get(4)?,
                read: read_at.is_some(),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn unread_notifications(&self, user: &User) -> StoreResult<u32> {
        let conn = self.conn();
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM notifications WHERE user_id = ?1 AND read_at IS NULL",
            params![user.id],
            |r| r.get(0),
        )?;
        Ok(n as u32)
    }

    pub fn mark_notifications_read(&self, user: &User) -> StoreResult<()> {
        self.conn().execute(
            "UPDATE notifications SET read_at = ?1 WHERE user_id = ?2 AND read_at IS NULL",
            params![now_ms(), user.id],
        )?;
        Ok(())
    }

    /// Removes expired sessions, old events, old read notifications, abandoned uploads and
    /// soft-deleted posts without a safety hold. Audit rows are never pruned here.
    pub fn prune(&self) -> StoreResult<PruneReport> {
        let conn = self.conn();
        let now = now_ms();
        let mut report = PruneReport::default();
        report.sessions = conn.execute(
            "DELETE FROM sessions WHERE expires_at <= ?1",
            params![now],
        )? as u64;
        report.events = conn.execute(
            "DELETE FROM events WHERE created_at < ?1",
            params![now - 30 * DAY_MS],
        )? as u64;
        report.notifications = conn.execute(
            "DELETE FROM notifications WHERE (read_at IS NOT NULL AND read_at < ?1) OR created_at < ?2",
            params![now - 90 * DAY_MS, now - 180 * DAY_MS],
        )? as u64;
        let abandoned: Vec<(String, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, owner_id FROM uploads u
                 WHERE u.state = 'pending' AND u.created_at < ?1
                   AND NOT EXISTS (SELECT 1 FROM posts p WHERE p.attachment_id = u.id)",
            )?;
            let rows = stmt.query_map(params![now - DAY_MS], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (id, owner_id) in &abandoned {
            // Only abandoned uploads nobody uses; remove the file then the row.
            let path = self.uploads_dir.join(format!("{id}.png"));
            let _ = fs::remove_file(path);
            conn.execute(
                "DELETE FROM uploads WHERE id = ?1 AND owner_id = ?2 AND state = 'pending'",
                params![id, owner_id],
            )?;
        }
        report.uploads = abandoned.len() as u64;
        let purged: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT p.id FROM posts p
                 WHERE p.state = 'deleted' AND p.deleted_at IS NOT NULL AND p.deleted_at < ?1
                   AND p.evidence_hold = 0
                   AND NOT EXISTS (SELECT 1 FROM safety_evidence e WHERE e.target_id = p.id)",
            )?;
            let rows = stmt.query_map(params![now - 30 * DAY_MS], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for id in &purged {
            conn.execute(
                "DELETE FROM reactions WHERE target_kind = 'post' AND target_id = ?1",
                params![id],
            )?;
            conn.execute(
                "DELETE FROM reactions WHERE target_kind = 'comment' AND target_id IN (SELECT id FROM comments WHERE post_id = ?1)",
                params![id],
            )?;
            conn.execute("DELETE FROM posts WHERE id = ?1", params![id])?;
        }
        report.posts = purged.len() as u64;
        drop(conn);
        Ok(report)
    }
}

/// What one maintenance pass removed.
#[derive(Clone, Copy, Debug, Default)]
pub struct PruneReport {
    pub sessions: u64,
    pub events: u64,
    pub notifications: u64,
    pub uploads: u64,
    pub posts: u64,
}

impl Store {
    /// Uploads a validated image for the signed-in account. It starts pending until a moderator
    /// approves it (or the post that uses it is approved).
    pub fn create_upload(&self, user: &User, bytes: &[u8]) -> StoreResult<Attachment> {
        require_active(user)?;
        let processed = process_image(bytes).map_err(StoreError::Invalid)?;
        let id = new_id();
        let path = self.uploads_dir.join(format!("{id}.png"));
        fs::write(&path, &processed.png)
            .map_err(|e| StoreError::Internal(format!("write upload: {e}")))?;
        let conn = self.conn();
        let now = now_ms();
        if let Err(e) = conn.execute(
            "INSERT INTO uploads (id, owner_id, sha256, width, height, bytes, state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)",
            params![
                id,
                user.id,
                processed.sha256,
                processed.width,
                processed.height,
                processed.png.len() as i64,
                now
            ],
        ) {
            let _ = fs::remove_file(&path);
            return Err(e.into());
        }
        Ok(Attachment {
            id: id.clone(),
            width: processed.width,
            height: processed.height,
            state: ContentState::Pending,
            url: format!("/v1/attachments/{id}"),
        })
    }

    /// Serves an upload's bytes only when the viewer may see it. Approved images attached to a
    /// published post are public; pending or refused images are visible to their owner and
    /// staff only. `id` must be a plain 32-character hex id, so it can never form a path.
    pub fn attachment_bytes(&self, viewer: Option<&User>, id: &str) -> StoreResult<Vec<u8>> {
        if id.len() != 32 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(StoreError::NotFound("That image does not exist.".into()));
        }
        let conn = self.conn();
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT owner_id, sha256, state FROM uploads WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((owner_id, _sha, state)) = row else {
            return Err(StoreError::NotFound("That image does not exist.".into()));
        };
        let is_owner_or_staff =
            viewer.is_some_and(|v| v.role.is_staff() || owner_id == v.id);
        let visible = match state.as_str() {
            "approved" => {
                is_owner_or_staff
                    || conn
                        .query_row(
                            "SELECT 1 FROM posts WHERE attachment_id = ?1 AND state = 'published' LIMIT 1",
                            params![id],
                            |r| r.get::<_, i64>(0),
                        )
                        .optional()?
                        .is_some()
            }
            _ => is_owner_or_staff,
        };
        if !visible {
            return Err(StoreError::NotFound("That image does not exist.".into()));
        }
        drop(conn);
        let path = self.uploads_dir.join(format!("{id}.png"));
        fs::read(&path).map_err(|_| StoreError::NotFound("That image does not exist.".into()))
    }

    /// Number of accounts holding the administrator role. Used to guard the last administrator
    /// and to allow the very first one to be created from `DUSK_COMMUNITY_BOOTSTRAP_ADMIN`.
    pub fn admin_count(&self) -> StoreResult<u32> {
        let n: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM users WHERE role = 'administrator'",
            [],
            |r| r.get(0),
        )?;
        Ok(n as u32)
    }

    /// Events after `after_id` visible to an optional viewer: public events for anonymous
    /// streams, plus that account's own notifications and, for staff, the staff queue.
    pub fn events_after_optional(
        &self,
        after_id: i64,
        user: Option<&User>,
        limit: usize,
    ) -> StoreResult<Vec<(i64, LiveEvent)>> {
        let conn = self.conn();
        let user_id = user.map_or("", |u| u.id.as_str());
        let staff = user.is_some_and(|u| u.role.is_staff());
        Self::events_after(&conn, after_id, user_id, staff, limit)
    }
}

// ---- shared helpers ---------------------------------------------------------------------------

pub(crate) const HOUR_MS: i64 = 60 * 60 * 1000;
pub(crate) const DAY_MS: i64 = 24 * HOUR_MS;
pub(crate) const SESSION_MS: i64 = 30 * DAY_MS;

pub(crate) fn require_active(user: &User) -> StoreResult<()> {
    match user.status {
        AccountStatus::Active => Ok(()),
        AccountStatus::Suspended => Err(StoreError::Forbidden(
            "Your account is suspended. You can still read and submit an appeal.".into(),
        )),
        AccountStatus::Banned => Err(StoreError::Forbidden(
            "Your account is banned. You can still read and submit an appeal.".into(),
        )),
    }
}

pub(crate) fn require_staff(user: &User) -> StoreResult<()> {
    if !user.role.is_staff() {
        return Err(StoreError::Forbidden(
            "This is a moderator area.".into(),
        ));
    }
    Ok(())
}

pub(crate) fn require_admin(user: &User) -> StoreResult<()> {
    if !user.role.is_admin() {
        return Err(StoreError::Forbidden(
            "This action needs an administrator.".into(),
        ));
    }
    Ok(())
}

pub(crate) fn role_from_db(value: &str) -> Role {
    Role::from_str(value).unwrap_or(Role::User)
}

pub(crate) fn trust_from_db(value: &str) -> TrustLevel {
    TrustLevel::from_str(value).unwrap_or(TrustLevel::New)
}

pub(crate) fn status_from_db(value: &str) -> AccountStatus {
    match value {
        "suspended" => AccountStatus::Suspended,
        "banned" => AccountStatus::Banned,
        _ => AccountStatus::Active,
    }
}

pub(crate) fn role_to_db(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Moderator => "moderator",
        Role::Administrator => "administrator",
    }
}

pub(crate) fn trust_to_db(trust: TrustLevel) -> &'static str {
    match trust {
        TrustLevel::New => "new",
        TrustLevel::Established => "established",
        TrustLevel::Trusted => "trusted",
        TrustLevel::Moderator => "moderator",
        TrustLevel::Administrator => "administrator",
    }
}

pub(crate) fn state_from_db(value: &str) -> ContentState {
    match value {
        "pending" => ContentState::Pending,
        "blocked" => ContentState::Blocked,
        "removed" => ContentState::Removed,
        "deleted" => ContentState::Deleted,
        _ => ContentState::Published,
    }
}

pub(crate) fn state_to_db(state: ContentState) -> &'static str {
    match state {
        ContentState::Pending => "pending",
        ContentState::Published => "published",
        ContentState::Blocked => "blocked",
        ContentState::Removed => "removed",
        ContentState::Deleted => "deleted",
    }
}

pub(crate) fn outcome_from_db(value: &str) -> ModerationOutcome {
    match value {
        "review" => ModerationOutcome::Review,
        "block" => ModerationOutcome::Block,
        "escalate" => ModerationOutcome::Escalate,
        _ => ModerationOutcome::Approve,
    }
}

pub(crate) fn notification_kind(value: &str) -> NotificationKind {
    match value {
        "reply" => NotificationKind::Reply,
        "reaction" => NotificationKind::Reaction,
        "moderation" => NotificationKind::Moderation,
        "appeal" => NotificationKind::Appeal,
        _ => NotificationKind::Announcement,
    }
}

pub(crate) fn notification_kind_db(kind: NotificationKind) -> &'static str {
    match kind {
        NotificationKind::Reply => "reply",
        NotificationKind::Reaction => "reaction",
        NotificationKind::Moderation => "moderation",
        NotificationKind::Appeal => "appeal",
        NotificationKind::Announcement => "announcement",
    }
}

pub(crate) fn report_reason_from_db(value: &str) -> ReportReason {
    ReportReason::from_slug(value).unwrap_or(ReportReason::Other)
}

pub(crate) fn report_status_from_db(value: &str) -> ReportStatus {
    match value {
        "reviewing" => ReportStatus::Reviewing,
        "resolved" => ReportStatus::Resolved,
        "dismissed" => ReportStatus::Dismissed,
        "escalated" => ReportStatus::Escalated,
        _ => ReportStatus::Received,
    }
}

pub(crate) fn report_status_to_db(status: ReportStatus) -> &'static str {
    match status {
        ReportStatus::Received => "received",
        ReportStatus::Reviewing => "reviewing",
        ReportStatus::Resolved => "resolved",
        ReportStatus::Dismissed => "dismissed",
        ReportStatus::Escalated => "escalated",
    }
}

pub(crate) fn appeal_status_from_db(value: &str) -> AppealStatus {
    match value {
        "under_review" => AppealStatus::UnderReview,
        "upheld" => AppealStatus::Upheld,
        "overturned" => AppealStatus::Overturned,
        "withdrawn" => AppealStatus::Withdrawn,
        _ => AppealStatus::Open,
    }
}

pub(crate) fn target_kind_from_db(value: &str) -> TargetKind {
    TargetKind::from_str(value).unwrap_or(TargetKind::Post)
}

pub(crate) fn target_kind_to_db(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Post => "post",
        TargetKind::Comment => "comment",
        TargetKind::Profile => "profile",
    }
}

pub(crate) fn react_kind_from_db(value: &str) -> ReactionKind {
    match value {
        "helpful" => ReactionKind::Helpful,
        _ => ReactionKind::Like,
    }
}

pub(crate) fn react_kind_to_db(kind: ReactionKind) -> &'static str {
    match kind {
        ReactionKind::Like => "like",
        ReactionKind::Helpful => "helpful",
    }
}

pub fn random_hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    if getrandom::fill(&mut bytes).is_err() {
        // getrandom on a supported platform does not fail; if it somehow does, refuse to hand
        // out a predictable token or salt by mixing the clock and address space only as a last
        // resort is not acceptable for secrets. Panic rather than issue a weak token.
        panic!("system randomness unavailable");
    }
    hex(&bytes)
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex(&digest)
}

pub(crate) fn token_hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

pub(crate) fn hash_password(password: &str) -> StoreResult<String> {
    let mut salt_bytes = [0u8; 16];
    getrandom::fill(&mut salt_bytes).map_err(|_| StoreError::Internal("randomness".into()))?;
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|_| StoreError::Internal("password salt".into()))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| StoreError::Internal("password hash".into()))
}

pub(crate) fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub(crate) fn create_session(conn: &Connection, user_id: &str, now: i64) -> StoreResult<String> {
    let token = random_hex(32);
    conn.execute(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![token_hash(&token), user_id, now, now + SESSION_MS],
    )?;
    Ok(token)
}

pub(crate) fn load_user_by_id(conn: &Connection, id: &str) -> StoreResult<Option<User>> {
    conn.query_row(
        "SELECT id, username, display_name, password_hash, created_at, trust, role, status,
                restriction_action, restriction_reason, restriction_until, restriction_at, bio, avatar_seed
         FROM users WHERE id = ?1",
        params![id],
        user_from_row,
    )
    .optional()
    .map_err(Into::into)
}

pub(crate) fn load_user_by_username(conn: &Connection, username: &str) -> StoreResult<Option<User>> {
    conn.query_row(
        "SELECT id, username, display_name, password_hash, created_at, trust, role, status,
                restriction_action, restriction_reason, restriction_until, restriction_at, bio, avatar_seed
         FROM users WHERE username = ?1",
        params![username],
        user_from_row,
    )
    .optional()
    .map_err(Into::into)
}

fn user_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get(0)?,
        username: r.get(1)?,
        display_name: r.get(2)?,
        password_hash: r.get(3)?,
        created_at: r.get(4)?,
        trust: trust_from_db(&r.get::<_, String>(5)?),
        role: role_from_db(&r.get::<_, String>(6)?),
        status: status_from_db(&r.get::<_, String>(7)?),
        restriction_action: r.get(8)?,
        restriction_reason: r.get(9)?,
        restriction_until: r.get(10)?,
        restriction_at: r.get(11)?,
        bio: r.get(12)?,
        avatar_seed: r.get(13)?,
    })
}

pub(crate) fn count_user_posts(conn: &Connection, user_id: &str) -> StoreResult<u32> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM posts WHERE author_id = ?1 AND state = 'published'",
        params![user_id],
        |r| r.get(0),
    )?;
    Ok(n as u32)
}

impl User {
    pub fn profile(&self, post_count: u32) -> Profile {
        Profile {
            id: self.id.clone(),
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            created_at: self.created_at,
            trust: self.trust,
            role: self.role,
            status: self.status,
            bio: self.bio.clone(),
            avatar_seed: self.avatar_seed.clone(),
            post_count,
            restriction: self.restriction(),
        }
    }
}

pub(crate) fn refresh_status(conn: &Connection, user: &mut User, now: i64) -> StoreResult<()> {
    if user.status == AccountStatus::Suspended
        && user.restriction_until.is_some_and(|until| until <= now)
    {
        conn.execute(
            "UPDATE users SET status = 'active', restriction_action = NULL, restriction_reason = '',
                    restriction_until = NULL, restriction_at = NULL
             WHERE id = ?1",
            params![user.id],
        )?;
        append_audit(
            conn,
            "system",
            "Dusk Community",
            "restriction_expired",
            &format!("user:{}", user.id),
            "temporary suspension ended",
            None,
        )?;
        user.status = AccountStatus::Active;
        user.restriction_action = None;
        user.restriction_reason.clear();
        user.restriction_until = None;
        user.restriction_at = None;
    }
    Ok(())
}

fn apply_role(
    conn: &Connection,
    actor_id: &str,
    actor_name: &str,
    username: &str,
    role: Role,
    reason: &str,
) -> StoreResult<Profile> {
    let username = normalize_username(username);
    let target = load_user_by_username(conn, &username)?
        .ok_or_else(|| StoreError::NotFound("No account has that username.".into()))?;
    if role != Role::Administrator && target.role == Role::Administrator {
        let others: i64 = conn.query_row(
            "SELECT COUNT(*) FROM users WHERE role = 'administrator' AND id != ?1",
            params![target.id],
            |r| r.get(0),
        )?;
        if others == 0 {
            return Err(StoreError::Conflict(
                "The community needs at least one administrator.".into(),
            ));
        }
    }
    let trust = match role {
        Role::Administrator => TrustLevel::Administrator,
        Role::Moderator => TrustLevel::Moderator,
        Role::User => match target.trust {
            TrustLevel::Moderator | TrustLevel::Administrator => TrustLevel::Trusted,
            other => other,
        },
    };
    conn.execute(
        "UPDATE users SET role = ?1, trust = ?2 WHERE id = ?3",
        params![role_to_db(role), trust_to_db(trust), target.id],
    )?;
    append_audit(
        conn,
        actor_id,
        actor_name,
        "role_changed",
        &format!("user:{}", target.id),
        &format!("{reason}: now {}", role.label()),
        None,
    )?;
    notify(
        conn,
        &target.id,
        NotificationKind::Moderation,
        format!("Your community role is now {}.", role.label()),
        None,
    )?;
    let count = count_user_posts(conn, &target.id)?;
    let mut target = target;
    target.role = role;
    target.trust = trust;
    Ok(target.profile(count))
}

/// Stores an immutable evidence snapshot (content plus context) for safety escalations. The
/// snapshot is JSON and hashed; only administrators can read it, with an audit entry.
pub(crate) fn record_evidence(
    conn: &Connection,
    target_kind: &str,
    target_id: &str,
    snapshot: &serde_json::Value,
    hold_reason: &str,
    created_by: Option<&str>,
) -> StoreResult<String> {
    let id = new_id();
    let text = snapshot.to_string();
    let sha = sha256_hex(text.as_bytes());
    let now = now_ms();
    conn.execute(
        "INSERT INTO safety_evidence (id, target_kind, target_id, snapshot, sha256, legal_hold, hold_reason, created_at, created_by)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8)",
        params![id, target_kind, target_id, text, sha, hold_reason, now, created_by],
    )?;
    Ok(id)
}

pub(crate) fn notify(
    conn: &Connection,
    user_id: &str,
    kind: NotificationKind,
    text: impl Into<String>,
    post_id: Option<&str>,
) -> StoreResult<()> {
    let id = new_id();
    let now = now_ms();
    let text = text.into();
    conn.execute(
        "INSERT INTO notifications (id, user_id, kind, text, post_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, user_id, notification_kind_db(kind), text, post_id, now],
    )?;
    let notice = Notification {
        id,
        kind,
        text,
        post_id: post_id.map(str::to_string),
        created_at: now,
        read: false,
    };
    Store::enqueue_event(conn, &format!("user:{user_id}"), &LiveEvent::Notification(notice))?;
    Ok(())
}

/// Appends one row to the tamper-evident audit chain. The table's triggers reject UPDATE and
/// DELETE; the hash covers the previous row, so removing or editing a row breaks verification.
pub(crate) fn append_audit(
    conn: &Connection,
    actor_id: &str,
    actor_name: &str,
    action: &str,
    subject: &str,
    reason: &str,
    action_id: Option<&str>,
) -> StoreResult<String> {
    let prev: String = conn
        .query_row(
            "SELECT hash FROM audit_log ORDER BY seq DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| "0".repeat(64));
    let id = new_id();
    let now = now_ms();
    let reason: String = reason.chars().take(500).collect();
    let input = format!(
        "{prev}|{id}|{actor_id}|{actor_name}|{action}|{subject}|{reason}|{now}|{}",
        action_id.unwrap_or("")
    );
    let hash = sha256_hex(input.as_bytes());
    conn.execute(
        "INSERT INTO audit_log (id, actor_id, actor_name, action, subject, reason, created_at, prev_hash, hash, action_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![id, actor_id, actor_name, action, subject, reason, now, prev, hash, action_id],
    )?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_idempotent_and_audit_is_append_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), vec![]).unwrap();
        // Opening again runs no duplicate migration.
        drop(store);
        let store = Store::open(dir.path(), vec![]).unwrap();
        let session = store.register("alice", "Alice", "correct horse battery").unwrap();
        let user = store.user_for_token(&session.token).unwrap();
        append_audit(&store.conn(), &user.id, &user.username, "note", "test", "one", None).unwrap();
        let conn = store.conn();
        assert!(conn.execute("UPDATE audit_log SET reason = 'changed'", []).is_err());
        assert!(conn.execute("DELETE FROM audit_log", []).is_err());
    }

    #[test]
    fn passwords_are_argon2_and_not_reused_salts() {
        let a = hash_password("correct horse battery").unwrap();
        let b = hash_password("correct horse battery").unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with("$argon2"));
        assert!(verify_password("correct horse battery", &a));
        assert!(!verify_password("wrong password here", &a));
    }
}
