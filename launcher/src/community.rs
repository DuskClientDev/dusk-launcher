//! Dusk Community in the launcher: the signed-in model, the background work every screen asks
//! for, and the handling of what those workers send back. The screens live in
//! `community_page.rs` (feed, posts, profiles, notifications, safety) and `community_mod.rs`
//! (the moderation dashboard); the HTTP client and on-disk cache are in `community_client.rs`.
//!
//! All network access happens on worker threads (`std::thread` + the blocking client), and the
//! UI thread only polls [`Community::rx`] from `Launcher::drain`. Nothing here invents content or
//! moderation results: a screen shows only what the configured server answered, and an
//! unconfigured or unreachable server leaves the community tools off.

use super::*;
use crate::community_client::{self as cc, ApiErr, Client, Config, SseSignal};
use crate::line_edit::{self, LineEdit};
use crate::community_text::TextArea;
use dusk_community::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The Community page's top-level tabs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tab {
    Feed,
    Notifications,
    Safety,
    Moderation,
}

/// The moderation dashboard's sections.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ModTab {
    Overview,
    Queue,
    Reports,
    Users,
    Appeals,
    Audit,
    Evidence,
}

/// A notice banner's tone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NoticeTone {
    Info,
    Good,
    Warn,
    Danger,
}

/// One-line inputs the community screens share. Values live in [`Community::texts`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Field {
    ServerUrl,
    AuthUsername,
    AuthDisplay,
    AuthPassword,
    FeedSearch,
    PostTitle,
    ServerName,
    ServerAddress,
    ServerVersion,
    ServerPlayers,
    ServerMods,
    ServerRegion,
    ServerDescription,
    LfgPlayers,
    LfgVersion,
    LfgMods,
    LfgSchedule,
    LfgRegion,
    LfgDescription,
    ProfileDisplay,
    ProfileBio,
    ModQueueReason,
    ModReportReason,
    ModReportHours,
    ModUserSearch,
    ModUserReason,
    ModUserHours,
    ModReverseReason,
    ModRoleUsername,
}

impl Field {
    pub(crate) fn max(self) -> usize {
        match self {
            Field::ServerUrl => 300,
            Field::AuthUsername => 32,
            Field::AuthDisplay => MAX_DISPLAY,
            Field::AuthPassword => MAX_PASSWORD,
            Field::FeedSearch => 80,
            Field::PostTitle => MAX_TITLE,
            Field::ServerName => 48,
            Field::ServerAddress => 80,
            Field::ServerVersion => 24,
            Field::ServerPlayers => 24,
            Field::ServerMods => 80,
            Field::ServerRegion => 32,
            Field::ServerDescription => 400,
            Field::LfgPlayers => 3,
            Field::LfgVersion => 24,
            Field::LfgMods => 80,
            Field::LfgSchedule => 48,
            Field::LfgRegion => 32,
            Field::LfgDescription => 300,
            Field::ProfileDisplay => MAX_DISPLAY,
            Field::ProfileBio => MAX_BIO,
            Field::ModQueueReason
            | Field::ModReportReason
            | Field::ModUserReason
            | Field::ModReverseReason => 500,
            Field::ModReportHours | Field::ModUserHours => 3,
            Field::ModUserSearch | Field::ModRoleUsername => 40,
        }
    }
}

/// Multi-line editors the community screens share. Values live in [`Community::areas`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum AreaField {
    PostBody,
    CommentBody,
    ReportDetails,
    AppealBody,
    ModAppealExplanation,
}

impl AreaField {
    pub(crate) fn max(self) -> usize {
        match self {
            AreaField::PostBody => MAX_BODY,
            AreaField::CommentBody => MAX_COMMENT,
            AreaField::ReportDetails | AreaField::AppealBody => MAX_DETAILS,
            AreaField::ModAppealExplanation => 1000,
        }
    }
}

/// What a block or mute button did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RelationOp {
    Block,
    Mute,
}

/// A report being written in the overlay dialog.
pub(crate) struct ReportForm {
    pub(crate) target_kind: TargetKind,
    pub(crate) target_id: String,
    pub(crate) target_label: String,
    pub(crate) excerpt: String,
    pub(crate) reason: Option<ReportReason>,
    pub(crate) sending: bool,
    pub(crate) error: Option<String>,
}

/// What a worker thread hands back to the UI thread. Every result is tagged with the
/// [`Community::epoch`] it was requested under, so an answer from before a sign-in, sign-out or
/// server change is dropped instead of landing in the new session.
pub(crate) enum Ev {
    Health(Result<Health, ApiErr>),
    Me(Result<Profile, ApiErr>),
    Auth {
        register: bool,
        result: Result<Session, ApiErr>,
    },
    Feed {
        append: bool,
        result: Result<FeedPage, ApiErr>,
    },
    Post {
        id: String,
        result: Result<PostView, ApiErr>,
    },
    Comments {
        post_id: String,
        result: Result<Vec<CommentView>, ApiErr>,
    },
    CreatedPost(Result<PostView, ApiErr>),
    EditedPost(Result<PostView, ApiErr>),
    DeletedPost {
        id: String,
        result: Result<(), ApiErr>,
    },
    CreatedComment {
        post_id: String,
        result: Result<CommentView, ApiErr>,
    },
    EditedComment {
        post_id: String,
        result: Result<CommentView, ApiErr>,
    },
    DeletedComment {
        post_id: String,
        id: String,
        result: Result<(), ApiErr>,
    },
    Reacted {
        kind: TargetKind,
        id: String,
        result: Result<ReactionResult, ApiErr>,
    },
    Uploaded(Result<Attachment, String>),
    Attachment {
        id: String,
        result: Result<PathBuf, String>,
    },
    Profile {
        username: String,
        result: Result<ProfileView, ApiErr>,
    },
    Relation {
        id: String,
        op: RelationOp,
        on: bool,
        result: Result<Relation, ApiErr>,
    },
    Reported(Result<ReportAck, ApiErr>),
    MyReports(Result<Vec<MyReport>, ApiErr>),
    MyActions(Result<Vec<MyAction>, ApiErr>),
    MyAppeals(Result<Vec<AppealView>, ApiErr>),
    AppealFiled(Result<AppealView, ApiErr>),
    Notifications(Result<Vec<Notification>, ApiErr>),
    NotificationsRead(Result<(), ApiErr>),
    UpdatedProfile(Result<Profile, ApiErr>),
    ModOverview(Result<ModOverview, ApiErr>),
    ModQueue(Result<Vec<QueueItem>, ApiErr>),
    ModReports(Result<Vec<ModReport>, ApiErr>),
    ModUsers(Result<Vec<ModUser>, ApiErr>),
    ModAppeals(Result<Vec<AppealView>, ApiErr>),
    ModAudit(Result<Vec<AuditEntry>, ApiErr>),
    ModAuditVerify(Result<AuditVerification, ApiErr>),
    ModEvidence(Result<Vec<EvidenceEntry>, ApiErr>),
    ModEvidenceGot {
        id: String,
        result: Result<serde_json::Value, ApiErr>,
    },
    ModDid {
        what: &'static str,
        clear: Vec<Field>,
        clear_area: Option<AreaField>,
        result: Result<(), ApiErr>,
    },
    Sse(SseSignal),
}

pub(crate) struct Community {
    pub(crate) config: Config,
    pub(crate) client: Option<Client>,
    pub(crate) tx: Sender<(u64, Ev)>,
    pub(crate) rx: Receiver<(u64, Ev)>,
    pub(crate) epoch: u64,
    sse_stop: Option<Arc<AtomicBool>>,
    pub(crate) sse_online: bool,
    pub(crate) sse_error: Option<String>,

    pub(crate) health: Option<Health>,
    pub(crate) health_error: Option<String>,
    pub(crate) health_checking: bool,
    pub(crate) me: Option<Profile>,
    pub(crate) me_checking: bool,
    pub(crate) session_expired: bool,

    pub(crate) tab: Tab,
    pub(crate) server_edit: bool,
    pub(crate) notice: Option<(NoticeTone, String)>,

    // Sign in / register.
    pub(crate) auth_open: bool,
    pub(crate) auth_register: bool,
    pub(crate) auth_error: Option<String>,
    pub(crate) auth_busy: bool,

    // Feed.
    pub(crate) feed: Vec<PostView>,
    pub(crate) next_cursor: Option<String>,
    pub(crate) feed_loading: bool,
    pub(crate) feed_error: Option<String>,
    pub(crate) feed_loaded: bool,
    pub(crate) feed_category: Option<Category>,
    pub(crate) feed_sort: Sort,
    pub(crate) feed_dirty: bool,
    pub(crate) feed_last: Option<Instant>,

    // A post and its comments.
    pub(crate) open_post: Option<PostView>,
    pub(crate) post_requested: Option<String>,
    pub(crate) post_loading: bool,
    pub(crate) post_dirty: bool,
    pub(crate) post_last: Option<Instant>,
    pub(crate) comments: Vec<CommentView>,
    pub(crate) comments_for: Option<String>,
    pub(crate) comments_loading: bool,
    pub(crate) composer_open: bool,
    pub(crate) compose_category: Category,
    pub(crate) compose_server_whitelist: bool,
    pub(crate) compose_lfg_voice: bool,
    pub(crate) compose_attachment: Option<Attachment>,
    pub(crate) uploading: bool,
    pub(crate) post_submitting: bool,
    pub(crate) editing_post: bool,
    pub(crate) editing_comment: Option<String>,
    pub(crate) reply_to: Option<String>,
    pub(crate) confirm_delete_post: bool,
    pub(crate) confirm_delete_comment: Option<String>,

    // Profiles.
    pub(crate) open_profile: Option<ProfileView>,
    pub(crate) profile_requested: Option<String>,
    pub(crate) profile_loading: bool,
    pub(crate) profile_editing: bool,

    // Reports.
    pub(crate) report: Option<ReportForm>,

    // Notifications and the player's own safety records.
    pub(crate) notifications: Vec<Notification>,
    pub(crate) notifications_loaded: bool,
    pub(crate) notifications_loading: bool,
    pub(crate) notifications_unread: u32,
    pub(crate) my_reports: Vec<MyReport>,
    pub(crate) my_actions: Vec<MyAction>,
    pub(crate) my_appeals: Vec<AppealView>,
    pub(crate) safety_loaded: bool,
    pub(crate) appeal_for: Option<String>,

    // Moderation dashboard.
    pub(crate) mod_tab: ModTab,
    pub(crate) mod_loading: bool,
    pub(crate) mod_dirty: bool,
    pub(crate) mod_last: Option<Instant>,
    pub(crate) mod_error: Option<String>,
    pub(crate) mod_overview: Option<ModOverview>,
    pub(crate) mod_queue: Vec<QueueItem>,
    pub(crate) mod_reports: Vec<ModReport>,
    pub(crate) mod_report_selected: Option<String>,
    pub(crate) mod_queue_selected: Option<String>,
    pub(crate) mod_report_action: String,
    pub(crate) mod_users: Vec<ModUser>,
    pub(crate) mod_users_loaded: bool,
    pub(crate) mod_user_selected: Option<String>,
    pub(crate) mod_appeals: Vec<AppealView>,
    pub(crate) mod_appeal_selected: Option<String>,
    pub(crate) mod_audit: Vec<AuditEntry>,
    pub(crate) mod_verify: Option<Result<AuditVerification, String>>,
    pub(crate) mod_evidence: Vec<EvidenceEntry>,
    pub(crate) mod_evidence_view: Option<(String, serde_json::Value)>,

    // Image previews and inputs.
    attachment_fetching: HashSet<String>,
    attachment_failed: HashSet<String>,
    pub(crate) texts: HashMap<Field, LineEdit>,
    pub(crate) areas: HashMap<AreaField, TextArea>,
    pub(crate) focus: HashMap<Field, FocusHandle>,
    pub(crate) area_focus: HashMap<AreaField, FocusHandle>,
    /// Which single-line field or multi-line editor has the keyboard, read each frame.
    pub(crate) focused: Option<Field>,
    pub(crate) focused_area: Option<AreaField>,
}

impl Community {
    pub(crate) fn new() -> Self {
        let config = cc::load_config();
        let env = cc::env_url();
        let base = env
            .clone()
            .unwrap_or_else(|| config.server_url.clone());
        // A token saved for one server is never sent to a different one an env override names.
        let token = match &env {
            Some(e) if *e != config.server_url => None,
            _ => config.token.clone(),
        };
        let client = (!base.is_empty()).then(|| Client::new(&base, token));
        let (tx, rx) = channel();
        Community {
            config,
            client,
            tx,
            rx,
            epoch: 0,
            sse_stop: None,
            sse_online: false,
            sse_error: None,
            health: None,
            health_error: None,
            health_checking: false,
            me: None,
            me_checking: false,
            session_expired: false,
            tab: Tab::Feed,
            server_edit: false,
            notice: None,
            auth_open: false,
            auth_register: false,
            auth_error: None,
            auth_busy: false,
            feed: Vec::new(),
            next_cursor: None,
            feed_loading: false,
            feed_error: None,
            feed_loaded: false,
            feed_category: None,
            feed_sort: Sort::Newest,
            feed_dirty: false,
            feed_last: None,
            open_post: None,
            post_requested: None,
            post_loading: false,
            post_dirty: false,
            post_last: None,
            comments: Vec::new(),
            comments_for: None,
            comments_loading: false,
            composer_open: false,
            compose_category: Category::Discussions,
            compose_server_whitelist: false,
            compose_lfg_voice: false,
            compose_attachment: None,
            uploading: false,
            post_submitting: false,
            editing_post: false,
            editing_comment: None,
            reply_to: None,
            confirm_delete_post: false,
            confirm_delete_comment: None,
            open_profile: None,
            profile_requested: None,
            profile_loading: false,
            profile_editing: false,
            report: None,
            notifications: Vec::new(),
            notifications_loaded: false,
            notifications_loading: false,
            notifications_unread: 0,
            my_reports: Vec::new(),
            my_actions: Vec::new(),
            my_appeals: Vec::new(),
            safety_loaded: false,
            appeal_for: None,
            mod_tab: ModTab::Overview,
            mod_loading: false,
            mod_dirty: false,
            mod_last: None,
            mod_error: None,
            mod_overview: None,
            mod_queue: Vec::new(),
            mod_reports: Vec::new(),
            mod_report_selected: None,
            mod_queue_selected: None,
            mod_report_action: "dismiss".into(),
            mod_users: Vec::new(),
            mod_users_loaded: false,
            mod_user_selected: None,
            mod_appeals: Vec::new(),
            mod_appeal_selected: None,
            mod_audit: Vec::new(),
            mod_verify: None,
            mod_evidence: Vec::new(),
            mod_evidence_view: None,
            attachment_fetching: HashSet::new(),
            attachment_failed: HashSet::new(),
            texts: HashMap::new(),
            areas: HashMap::new(),
            focus: HashMap::new(),
            area_focus: HashMap::new(),
            focused: None,
            focused_area: None,
        }
    }

    /// The server URL in the environment overrides the saved one without changing it.
    pub(crate) fn active_url(&self) -> String {
        cc::env_url().unwrap_or_else(|| self.config.server_url.clone())
    }

    pub(crate) fn configured(&self) -> bool {
        !self.active_url().is_empty()
    }

    pub(crate) fn online(&self) -> bool {
        self.health.as_ref().is_some_and(|h| h.ok)
    }

    pub(crate) fn staff(&self) -> bool {
        self.me.as_ref().is_some_and(|m| m.role.is_staff())
    }

    pub(crate) fn admin(&self) -> bool {
        self.me.as_ref().is_some_and(|m| m.role.is_admin())
    }

    pub(crate) fn can_write(&self) -> bool {
        self.me.as_ref().is_some_and(|m| m.status.can_write())
    }

    /// Rebuilds the client from the saved URL (or the environment override) and token, dropping
    /// every in-flight answer.
    pub(crate) fn rebuild(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        let env = cc::env_url();
        let base = self.active_url();
        let token = match &env {
            Some(e) if *e != self.config.server_url => None,
            _ => self.config.token.clone(),
        };
        self.client = (!base.is_empty()).then(|| Client::new(&base, token));
    }

    /// Starts (or restarts) the live event stream for the current session.
    pub(crate) fn restart_sse(&mut self) {
        if let Some(stop) = self.sse_stop.take() {
            stop.store(true, AtomicOrdering::SeqCst);
        }
        self.sse_online = false;
        self.sse_error = None;
        let Some(client) = self.client.clone() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let last_id = Arc::new(Mutex::new(None::<i64>));
        let tx = self.tx.clone();
        let epoch = self.epoch;
        client.spawn_events(stop.clone(), last_id, move |signal| {
            let _ = tx.send((epoch, Ev::Sse(signal)));
        });
        self.sse_stop = Some(stop);
    }

    /// Runs `f` on a worker thread with the configured client and sends the answer back.
    pub(crate) fn spawn(&self, f: impl FnOnce(&Client) -> Ev + Send + 'static) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let tx = self.tx.clone();
        let epoch = self.epoch;
        std::thread::spawn(move || {
            let ev = f(&client);
            let _ = tx.send((epoch, ev));
        });
    }

    /// Runs a best-effort call whose answer the UI doesn't wait for.
    pub(crate) fn spawn_detached(&self, f: impl FnOnce(&Client) + Send + 'static) {
        let Some(client) = self.client.clone() else {
            return;
        };
        std::thread::spawn(move || f(&client));
    }

    pub(crate) fn set_notice(&mut self, tone: NoticeTone, message: impl Into<String>) {
        self.notice = Some((tone, message.into()));
    }

    /// A preview path for an approved or own attachment, fetched and cached once. Called while
    /// drawing; the fetch runs on a worker and never blocks the frame.
    pub(crate) fn attachment_path(&mut self, id: &str) -> Option<PathBuf> {
        if let Some(path) = cc::cached_attachment(id) {
            return Some(path);
        }
        if self.attachment_failed.contains(id) || !self.attachment_fetching.insert(id.to_string()) {
            return None;
        }
        let id_owned = id.to_string();
        let Some(client) = self.client.clone() else {
            self.attachment_fetching.remove(id);
            return None;
        };
        let tx = self.tx.clone();
        let epoch = self.epoch;
        std::thread::spawn(move || {
            let result = client
                .attachment_bytes(&id_owned)
                .and_then(|bytes| {
                    cc::save_attachment_preview(&id_owned, &bytes).map_err(|message| ApiErr {
                        status: 0,
                        message,
                    })
                })
                .map_err(|e| e.message);
            let _ = tx.send((
                epoch,
                Ev::Attachment {
                    id: id_owned,
                    result,
                },
            ));
        });
        None
    }

    pub(crate) fn text_value(&self, f: Field) -> String {
        self.texts.get(&f).map(|e| e.text().to_string()).unwrap_or_default()
    }

    pub(crate) fn area_value(&self, f: AreaField) -> String {
        self.areas.get(&f).map(|a| a.text().to_string()).unwrap_or_default()
    }

    pub(crate) fn clear_text(&mut self, f: Field) {
        if let Some(e) = self.texts.get_mut(&f) {
            e.set(String::new());
        }
    }

    pub(crate) fn clear_area(&mut self, f: AreaField) {
        if let Some(a) = self.areas.get_mut(&f) {
            a.set(String::new());
        }
    }

    /// Which community field or editor holds the keyboard this frame: called at the top of the
    /// launcher's render, as `servers.note_focus` is.
    pub(crate) fn note_focus(&mut self, window: &mut Window, _cx: &mut App) {
        self.focused = self
            .focus
            .iter()
            .find(|(_, h)| h.is_focused(window))
            .map(|(f, _)| *f);
        self.focused_area = self
            .area_focus
            .iter()
            .find(|(_, h)| h.is_focused(window))
            .map(|(f, _)| *f);
    }
}

impl Launcher {
    // ---- lifecycle --------------------------------------------------------------------------

    /// Called when the Community page is opened: checks the connection, loads what the current
    /// tab shows, and keeps the live stream running while a server is configured.
    pub(crate) fn community_enter(&mut self) {
        if !self.community.configured() {
            return;
        }
        if self.community.sse_stop.is_none() && self.community.client.is_some() {
            self.community.restart_sse();
        }
        if self.community.health.is_none() && !self.community.health_checking {
            self.c_check_health();
            return;
        }
        if !self.community.online() {
            return;
        }
        if self.community.config.token.is_some()
            && self.community.me.is_none()
            && !self.community.me_checking
        {
            self.c_load_me();
        }
        if !self.community.feed_loaded && !self.community.feed_loading {
            self.c_load_feed(false);
        }
        if self.community.config.token.is_some() && !self.community.notifications_loaded {
            self.c_load_notifications();
        }
        if self.community.config.token.is_some() && self.community.tab == Tab::Safety {
            self.c_load_safety();
        }
        if self.community.staff() && self.community.tab == Tab::Moderation {
            self.c_mod_refresh();
        }
    }

    /// Leaving the page drops the report or edit overlays; the session and feed stay.
    pub(crate) fn community_leave(&mut self) {
        self.community.report = None;
        self.community.profile_editing = false;
        self.community.editing_post = false;
        self.community.reply_to = None;
        self.community.editing_comment = None;
        self.community.confirm_delete_post = false;
        self.community.confirm_delete_comment = None;
    }

    /// Escape closes the innermost community overlay or edit. Whether it did.
    pub(crate) fn community_escape(&mut self) -> bool {
        if self.page != Page::Community {
            return false;
        }
        if self.community.report.is_some() {
            self.community.report = None;
            return true;
        }
        if self.community.editing_post {
            self.community.editing_post = false;
            return true;
        }
        if self.community.profile_editing {
            self.community.profile_editing = false;
            return true;
        }
        if self.community.editing_comment.is_some() || self.community.reply_to.is_some() {
            self.community.editing_comment = None;
            self.community.reply_to = None;
            self.community.clear_area(AreaField::CommentBody);
            return true;
        }
        if self.community.appeal_for.is_some() {
            self.community.appeal_for = None;
            self.community.clear_area(AreaField::AppealBody);
            return true;
        }
        if self.community.confirm_delete_post {
            self.community.confirm_delete_post = false;
            return true;
        }
        if self.community.confirm_delete_comment.is_some() {
            self.community.confirm_delete_comment = None;
            return true;
        }
        false
    }

    // ---- server settings and connection -----------------------------------------------------

    /// Saves the typed server address, checks it, and starts over with a clean session.
    pub(crate) fn c_connect_server(&mut self) {
        let raw = self.community.text_value(Field::ServerUrl);
        let url = match cc::normalise_url(&raw) {
            Ok(url) => url,
            Err(message) => {
                self.community.set_notice(NoticeTone::Danger, message);
                return;
            }
        };
        let same = self.community.config.server_url == url;
        self.community.config.server_url = url.clone();
        if !same {
            // A token belongs to one server; never send it to another address.
            self.community.config.token = None;
            self.community.me = None;
            self.community.session_expired = false;
        }
        if let Err(e) = cc::save_config(&self.community.config) {
            self.community.set_notice(NoticeTone::Danger, e);
            return;
        }
        self.community.health = None;
        self.community.health_error = None;
        self.community.health_checking = false;
        self.community.feed = Vec::new();
        self.community.feed_loaded = false;
        self.community.feed_loading = false;
        self.community.feed_error = None;
        self.community.next_cursor = None;
        self.community.feed_dirty = false;
        self.community.open_post = None;
        self.community.open_profile = None;
        self.community.comments.clear();
        self.community.comments_for = None;
        self.community.notifications.clear();
        self.community.notifications_loaded = false;
        self.community.notifications_loading = false;
        self.community.notifications_unread = 0;
        self.community.safety_loaded = false;
        self.community.my_reports.clear();
        self.community.my_actions.clear();
        self.community.my_appeals.clear();
        self.community.mod_overview = None;
        self.community.mod_queue.clear();
        self.community.mod_reports.clear();
        self.community.mod_report_selected = None;
        self.community.mod_queue_selected = None;
        self.community.mod_users.clear();
        self.community.mod_users_loaded = false;
        self.community.mod_user_selected = None;
        self.community.mod_appeals.clear();
        self.community.mod_appeal_selected = None;
        self.community.mod_audit.clear();
        self.community.mod_verify = None;
        self.community.mod_evidence.clear();
        self.community.mod_evidence_view = None;
        self.community.mod_tab = ModTab::Overview;
        self.community.tab = Tab::Feed;
        self.community.server_edit = false;
        if self.community.tab == Tab::Moderation {
            self.community.tab = Tab::Feed;
        }
        self.community.rebuild();
        self.community.restart_sse();
        self.community.set_notice(NoticeTone::Info, format!("Checking {url}…"));
        self.c_check_health();
    }

    /// Re-opens the server address form (from the connection strip).
    pub(crate) fn c_open_server_edit(&mut self) {
        let url = self.community.active_url();
        self.community.texts.insert(
            Field::ServerUrl,
            LineEdit::new(url, Field::ServerUrl.max(), 56),
        );
        self.community.server_edit = true;
    }

    /// Opens or closes the server settings form.
    pub(crate) fn c_close_server_edit(&mut self) {
        self.community.server_edit = false;
    }

    /// Forgets the saved server and session.
    pub(crate) fn c_forget_server(&mut self) {
        self.community.config.server_url = String::new();
        self.community.config.token = None;
        let _ = cc::save_config(&self.community.config);
        self.community.health = None;
        self.community.health_error = None;
        self.community.health_checking = false;
        self.community.me = None;
        self.community.me_checking = false;
        self.community.session_expired = false;
        self.community.feed.clear();
        self.community.feed_loaded = false;
        self.community.feed_loading = false;
        self.community.feed_error = None;
        self.community.open_post = None;
        self.community.open_profile = None;
        self.community.comments.clear();
        self.community.comments_for = None;
        self.community.notifications.clear();
        self.community.notifications_loaded = false;
        self.community.notifications_unread = 0;
        self.community.safety_loaded = false;
        self.community.my_reports.clear();
        self.community.my_actions.clear();
        self.community.my_appeals.clear();
        self.community.appeal_for = None;
        self.community.mod_overview = None;
        self.community.mod_queue.clear();
        self.community.mod_reports.clear();
        self.community.mod_users.clear();
        self.community.mod_users_loaded = false;
        self.community.mod_appeals.clear();
        self.community.mod_audit.clear();
        self.community.mod_verify = None;
        self.community.mod_evidence.clear();
        self.community.mod_evidence_view = None;
        self.community.tab = Tab::Feed;
        self.community.server_edit = false;
        self.community.rebuild();
        self.community.restart_sse();
        self.community.notice = None;
    }

    pub(crate) fn c_check_health(&mut self) {
        if !self.community.configured() || self.community.health_checking {
            return;
        }
        self.community.health_checking = true;
        self.community.health_error = None;
        self.community.spawn(|client| Ev::Health(client.health()));
    }

    fn c_session_lost(&mut self) {
        let had_token = self.community.config.token.take().is_some();
        let _ = cc::save_config(&self.community.config);
        self.community.me = None;
        self.community.me_checking = false;
        self.community.notifications.clear();
        self.community.notifications_loaded = false;
        self.community.notifications_loading = false;
        self.community.notifications_unread = 0;
        self.community.safety_loaded = false;
        self.community.my_reports.clear();
        self.community.my_actions.clear();
        self.community.my_appeals.clear();
        self.community.appeal_for = None;
        self.community.mod_overview = None;
        self.community.mod_queue.clear();
        self.community.mod_reports.clear();
        self.community.mod_report_selected = None;
        self.community.mod_queue_selected = None;
        self.community.mod_users.clear();
        self.community.mod_users_loaded = false;
        self.community.mod_appeals.clear();
        self.community.mod_appeal_selected = None;
        self.community.mod_audit.clear();
        self.community.mod_verify = None;
        self.community.mod_evidence.clear();
        self.community.mod_evidence_view = None;
        if self.community.tab == Tab::Moderation {
            self.community.tab = Tab::Feed;
        }
        if self.community.auth_open {
            self.community.auth_open = false;
        }
        self.community.rebuild();
        self.community.restart_sse();
        self.community.feed_loaded = false;
        self.community.set_notice(
            NoticeTone::Warn,
            "Your session ended. Sign in again to post, react or see your reports.",
        );
        if had_token && self.community.online() {
            self.c_load_feed(false);
        }
    }

    /// Turns an API error into the message a banner shows, ending the session on a 401.
    fn c_error(&mut self, e: ApiErr) -> String {
        if e.session() {
            self.c_session_lost();
            "Your session ended. Sign in again.".into()
        } else {
            e.message
        }
    }

    // ---- sign in / register -----------------------------------------------------------------

    pub(crate) fn c_auth_submit(&mut self) {
        if self.community.auth_busy {
            return;
        }
        let register = self.community.auth_register;
        let username = self.community.text_value(Field::AuthUsername).trim().to_string();
        let password = self.community.text_value(Field::AuthPassword);
        let display = self.community.text_value(Field::AuthDisplay).trim().to_string();
        if username.is_empty() || password.is_empty() {
            self.community.auth_error = Some("Enter your username and password.".into());
            return;
        }
        if register && display.is_empty() {
            self.community.auth_error = Some("Choose a display name.".into());
            return;
        }
        self.community.auth_busy = true;
        self.community.auth_error = None;
        self.community.spawn(move |client| Ev::Auth {
            register,
            result: if register {
                client.register(&username, &display, &password)
            } else {
                client.login(&username, &password)
            },
        });
    }

    pub(crate) fn c_logout(&mut self) {
        self.community.spawn_detached(|client| client.logout());
        self.community.config.token = None;
        let _ = cc::save_config(&self.community.config);
        self.community.me = None;
        self.community.me_checking = false;
        self.community.session_expired = false;
        self.community.auth_open = false;
        self.community.auth_error = None;
        self.community.auth_busy = false;
        self.community.report = None;
        self.community.notifications.clear();
        self.community.notifications_loaded = false;
        self.community.notifications_loading = false;
        self.community.notifications_unread = 0;
        self.community.safety_loaded = false;
        self.community.my_reports.clear();
        self.community.my_actions.clear();
        self.community.my_appeals.clear();
        self.community.appeal_for = None;
        self.community.mod_overview = None;
        self.community.mod_queue.clear();
        self.community.mod_reports.clear();
        self.community.mod_report_selected = None;
        self.community.mod_queue_selected = None;
        self.community.mod_users.clear();
        self.community.mod_users_loaded = false;
        self.community.mod_user_selected = None;
        self.community.mod_appeals.clear();
        self.community.mod_appeal_selected = None;
        self.community.mod_audit.clear();
        self.community.mod_verify = None;
        self.community.mod_evidence.clear();
        self.community.mod_evidence_view = None;
        if self.community.tab == Tab::Moderation {
            self.community.tab = Tab::Feed;
        }
        self.community.profile_editing = false;
        self.community.editing_post = false;
        self.community.editing_comment = None;
        self.community.reply_to = None;
        self.community.clear_text(Field::AuthPassword);
        self.community.rebuild();
        self.community.restart_sse();
        self.community.feed_loaded = false;
        self.community.feed_dirty = false;
        if self.community.online() {
            self.c_load_feed(false);
        }
        self.community.set_notice(NoticeTone::Info, "Signed out.");
    }

    fn c_load_me(&mut self) {
        if self.community.config.token.is_none() || self.community.me_checking {
            return;
        }
        self.community.me_checking = true;
        self.community.spawn(|client| Ev::Me(client.me()));
    }

    // ---- feed -------------------------------------------------------------------------------

    pub(crate) fn c_load_feed(&mut self, append: bool) {
        if self.community.feed_loading || self.community.client.is_none() {
            return;
        }
        if append && self.community.next_cursor.is_none() {
            return;
        }
        if !self.community.online() {
            return;
        }
        self.community.feed_loading = true;
        if !append {
            self.community.feed_error = None;
        }
        let query = FeedQuery {
            category: self.community.feed_category,
            sort: self.community.feed_sort,
            q: self.community.text_value(Field::FeedSearch).trim().to_string(),
            cursor: if append { self.community.next_cursor.clone() } else { None },
            limit: PAGE,
        };
        self.community.spawn(move |client| Ev::Feed {
            append,
            result: client.feed(&query),
        });
    }

    pub(crate) fn c_set_category(&mut self, category: Option<Category>) {
        self.community.feed_category = category;
        self.community.feed_loaded = false;
        self.community.feed_dirty = false;
        self.c_load_feed(false);
    }

    pub(crate) fn c_set_sort(&mut self, sort: Sort) {
        if self.community.feed_sort != sort {
            self.community.feed_sort = sort;
            self.community.feed_loaded = false;
            self.community.feed_dirty = false;
            self.c_load_feed(false);
        }
    }

    /// Runs the feed's search box (Enter or the Search button).
    pub(crate) fn c_search_feed(&mut self) {
        if self.community.feed_loading {
            return;
        }
        self.community.feed_loaded = false;
        self.community.feed_dirty = false;
        self.c_load_feed(false);
    }

    pub(crate) fn c_refresh_feed(&mut self) {
        if !self.community.online() {
            self.c_check_health();
            return;
        }
        if !self.community.feed_loading {
            self.community.feed_dirty = false;
            self.c_load_feed(false);
        }
        if self.community.config.token.is_some() {
            self.community.notifications_loaded = false;
            self.c_load_notifications();
        }
    }

    // ---- posts, comments, reactions ---------------------------------------------------------

    pub(crate) fn c_open_post(&mut self, id: &str) {
        self.community.tab = Tab::Feed;
        self.community.composer_open = false;
        self.community.open_profile = None;
        self.community.profile_requested = None;
        self.community.profile_loading = false;
        self.community.open_post = None;
        self.community.post_requested = Some(id.to_string());
        self.community.post_loading = true;
        self.community.post_dirty = false;
        self.community.comments.clear();
        self.community.comments_for = Some(id.to_string());
        self.community.comments_loading = true;
        self.community.editing_post = false;
        self.community.editing_comment = None;
        self.community.reply_to = None;
        self.community.confirm_delete_post = false;
        self.community.confirm_delete_comment = None;
        let id_owned = id.to_string();
        let id_comments = id.to_string();
        self.community.spawn(move |client| Ev::Post {
            id: id_owned,
            result: client.get_post(&id_comments),
        });
        self.c_load_comments(id);
    }

    fn c_load_comments(&mut self, post_id: &str) {
        let id = post_id.to_string();
        self.community.comments_loading = true;
        self.community.spawn(move |client| Ev::Comments {
            post_id: id.clone(),
            result: client.comments(&id),
        });
    }

    fn c_refresh_post(&mut self, post_id: &str) {
        let id = post_id.to_string();
        self.community.post_last = Some(Instant::now());
        self.community.post_dirty = false;
        self.community.spawn(move |client| Ev::Post {
            id: id.clone(),
            result: client.get_post(&id),
        });
        self.c_load_comments(post_id);
    }

    pub(crate) fn c_back_to_feed(&mut self) {
        self.community.open_post = None;
        self.community.open_profile = None;
        self.community.post_requested = None;
        self.community.post_loading = false;
        self.community.profile_requested = None;
        self.community.profile_loading = false;
        self.community.profile_editing = false;
        self.community.comments.clear();
        self.community.comments_for = None;
        self.community.editing_post = false;
        self.community.editing_comment = None;
        self.community.reply_to = None;
        self.community.confirm_delete_post = false;
        self.community.confirm_delete_comment = None;
    }

    pub(crate) fn c_open_composer(&mut self) {
        self.community.tab = Tab::Feed;
        self.community.composer_open = true;
        self.community.editing_post = false;
        self.community.open_post = None;
        self.community.open_profile = None;
        self.community.compose_attachment = None;
        if self.community.compose_category == Category::Announcements && !self.community.staff() {
            self.community.compose_category = Category::Discussions;
        }
    }

    pub(crate) fn c_close_composer(&mut self) {
        self.community.composer_open = false;
    }

    pub(crate) fn c_cancel_edit_post(&mut self) {
        self.community.editing_post = false;
        self.community.confirm_delete_post = false;
    }

    /// Starts replying to a comment: the comment editor points at it.
    pub(crate) fn c_start_reply(&mut self, comment_id: &str) {
        self.community.reply_to = Some(comment_id.to_string());
        self.community.editing_comment = None;
        self.community.clear_area(AreaField::CommentBody);
        self.community.confirm_delete_comment = None;
    }

    /// Leaves reply or comment-editing mode.
    pub(crate) fn c_cancel_comment_edit(&mut self) {
        self.community.reply_to = None;
        self.community.editing_comment = None;
        self.community.clear_area(AreaField::CommentBody);
    }

    pub(crate) fn c_cancel_profile_edit(&mut self) {
        self.community.profile_editing = false;
    }

    /// Closes the report dialog without sending.
    pub(crate) fn c_close_report(&mut self) {
        if self.community.report.as_ref().is_some_and(|r| r.sending) {
            return;
        }
        self.community.report = None;
        self.community.clear_area(AreaField::ReportDetails);
    }

    pub(crate) fn c_pick_report_reason(&mut self, reason: ReportReason) {
        if let Some(form) = self.community.report.as_mut() {
            form.reason = Some(reason);
            form.error = None;
        }
    }

    pub(crate) fn c_open_appeal(&mut self, action_id: &str) {
        self.community.appeal_for = Some(action_id.to_string());
        self.community.clear_area(AreaField::AppealBody);
    }

    pub(crate) fn c_close_appeal(&mut self) {
        self.community.appeal_for = None;
        self.community.clear_area(AreaField::AppealBody);
    }

    pub(crate) fn c_remove_attachment(&mut self) {
        self.community.compose_attachment = None;
    }

    /// A live-event notification or a list row opens its post when it has one, else the safety
    /// tab.
    pub(crate) fn c_open_notification(&mut self, index: usize) {
        let Some(n) = self.community.notifications.get(index).cloned() else {
            return;
        };
        if let Some(post_id) = n.post_id {
            self.c_open_post(&post_id);
            return;
        }
        if n.kind == NotificationKind::Moderation || n.kind == NotificationKind::Appeal {
            self.c_go_tab(Tab::Safety);
        } else {
            self.c_go_tab(Tab::Feed);
        }
        if !n.read {
            self.c_mark_notifications_read();
        }
    }

    /// Files the post composer's image: the picker hands back a path, the worker reads it with a
    /// cap and uploads the raw bytes. The server re-encodes it and holds it for review.
    pub(crate) fn c_choose_attachment(&mut self, cx: &mut Context<Self>) {
        if self.community.uploading {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr("Choose image").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.c_upload_attachment(path);
                cx.notify();
            });
        })
        .detach();
    }

    fn c_upload_attachment(&mut self, path: PathBuf) {
        if self.community.uploading {
            return;
        }
        let Some(client) = self.community.client.clone() else {
            return;
        };
        self.community.uploading = true;
        self.community.set_notice(NoticeTone::Info, "Uploading image…");
        let tx = self.community.tx.clone();
        let epoch = self.community.epoch;
        std::thread::spawn(move || {
            let result = read_upload(&path).and_then(|bytes| {
                client.upload(&bytes).map_err(|e| {
                    if e.session() {
                        "Sign in again to upload an image.".to_string()
                    } else {
                        e.message
                    }
                })
            });
            let _ = tx.send((epoch, Ev::Uploaded(result)));
        });
    }

    pub(crate) fn c_submit_post(&mut self) {
        if self.community.post_submitting {
            return;
        }
        let category = self.community.compose_category;
        let title = self.community.text_value(Field::PostTitle).trim().to_string();
        let body = self.community.area_value(AreaField::PostBody).trim().to_string();
        if title.is_empty() || body.is_empty() {
            self.community
                .set_notice(NoticeTone::Warn, "Add a title and a message before posting.");
            return;
        }
        let server = (category == Category::Servers).then(|| ServerListing {
            name: self.community.text_value(Field::ServerName).trim().to_string(),
            address: self.community.text_value(Field::ServerAddress).trim().to_string(),
            version: self.community.text_value(Field::ServerVersion).trim().to_string(),
            players: self.community.text_value(Field::ServerPlayers).trim().to_string(),
            mods: self.community.text_value(Field::ServerMods).trim().to_string(),
            region: self.community.text_value(Field::ServerRegion).trim().to_string(),
            whitelist: self.community.compose_server_whitelist,
            description: self.community.text_value(Field::ServerDescription).trim().to_string(),
        });
        let lfg = if category == Category::LookingForGroup {
            let players_text = self.community.text_value(Field::LfgPlayers);
            let players: u8 = match players_text.trim().parse::<u16>() {
                Ok(n) if (1..=100).contains(&n) => n as u8,
                _ => {
                    self.community.set_notice(
                        NoticeTone::Warn,
                        "Enter how many players you are looking for (1 to 100).",
                    );
                    return;
                }
            };
            Some(LfgListing {
                players,
                version: self.community.text_value(Field::LfgVersion).trim().to_string(),
                mods: self.community.text_value(Field::LfgMods).trim().to_string(),
                schedule: self.community.text_value(Field::LfgSchedule).trim().to_string(),
                region: self.community.text_value(Field::LfgRegion).trim().to_string(),
                voice: self.community.compose_lfg_voice,
                description: self.community.text_value(Field::LfgDescription).trim().to_string(),
            })
        } else {
            None
        };
        let draft = PostDraft {
            category,
            title,
            body,
            attachment_id: self.community.compose_attachment.as_ref().map(|a| a.id.clone()),
            server,
            lfg,
        };
        self.community.post_submitting = true;
        self.community.spawn(move |client| Ev::CreatedPost(client.create_post(&draft)));
    }

    pub(crate) fn c_start_edit_post(&mut self) {
        let Some(post) = self.community.open_post.clone() else {
            return;
        };
        let title = LineEdit::new(post.title.clone(), Field::PostTitle.max(), 48);
        self.community.texts.insert(Field::PostTitle, title);
        let body = TextArea::new(post.body.clone(), AreaField::PostBody.max());
        self.community.areas.insert(AreaField::PostBody, body);
        self.community.editing_post = true;
        self.community.confirm_delete_post = false;
    }

    pub(crate) fn c_submit_edit_post(&mut self) {
        let Some(post) = self.community.open_post.clone() else {
            return;
        };
        let title = self.community.text_value(Field::PostTitle).trim().to_string();
        let body = self.community.area_value(AreaField::PostBody).trim().to_string();
        if title.is_empty() || body.is_empty() {
            self.community
                .set_notice(NoticeTone::Warn, "A post needs a title and a message.");
            return;
        }
        let id = post.id.clone();
        self.community.spawn(move |client| Ev::EditedPost(client.edit_post(&id, &PostEdit { title, body })));
    }

    pub(crate) fn c_delete_post(&mut self) {
        let Some(post) = self.community.open_post.clone() else {
            return;
        };
        let id = post.id.clone();
        let id2 = id.clone();
        self.community.spawn(move |client| Ev::DeletedPost {
            id: id2,
            result: client.delete_post(&id),
        });
    }

    pub(crate) fn c_submit_comment(&mut self) {
        let Some(post) = self.community.open_post.clone() else {
            return;
        };
        let body = self.community.area_value(AreaField::CommentBody).trim().to_string();
        if body.is_empty() {
            self.community.set_notice(NoticeTone::Warn, "Write a comment first.");
            return;
        }
        if let Some(comment_id) = self.community.editing_comment.clone() {
            let post_id = post.id.clone();
            self.community.spawn(move |client| Ev::EditedComment {
                post_id,
                result: client.edit_comment(&comment_id, &body),
            });
        } else {
            let post_id = post.id.clone();
            let draft = CommentDraft {
                body,
                parent_id: self.community.reply_to.clone(),
            };
            let post_id2 = post_id.clone();
            self.community.spawn(move |client| Ev::CreatedComment {
                post_id: post_id2,
                result: client.create_comment(&post_id, &draft),
            });
        }
    }

    pub(crate) fn c_start_edit_comment(&mut self, id: &str) {
        let Some(comment) = self.community.comments.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        let area = TextArea::new(comment.body.clone(), AreaField::CommentBody.max());
        self.community.areas.insert(AreaField::CommentBody, area);
        self.community.editing_comment = Some(id.to_string());
        self.community.reply_to = None;
    }

    pub(crate) fn c_delete_comment(&mut self, id: &str) {
        let post_id = self.community.open_post.as_ref().map(|p| p.id.clone()).unwrap_or_default();
        let id = id.to_string();
        self.community.spawn(move |client| Ev::DeletedComment {
            post_id: post_id.clone(),
            result: client.delete_comment(&id),
            id,
        });
    }

    pub(crate) fn c_react(&mut self, kind: TargetKind, id: &str, reaction: ReactionKind) {
        let id_owned = id.to_string();
        self.community.spawn(move |client| Ev::Reacted {
            kind,
            id: id_owned.clone(),
            result: client.react(kind, &id_owned, reaction),
        });
    }

    // ---- profiles, blocks, mutes, reports ---------------------------------------------------

    pub(crate) fn c_open_profile(&mut self, username: &str) {
        self.community.tab = Tab::Feed;
        self.community.composer_open = false;
        self.community.open_post = None;
        self.community.post_requested = None;
        self.community.post_loading = false;
        self.community.editing_post = false;
        self.community.open_profile = None;
        self.community.profile_requested = Some(username.to_string());
        self.community.profile_loading = true;
        self.community.profile_editing = false;
        let username_owned = username.to_string();
        self.community.spawn(move |client| Ev::Profile {
            username: username_owned.clone(),
            result: client.profile(&username_owned),
        });
    }

    /// Opens the sign-in card (or the register one) from a button on the page.
    pub(crate) fn c_open_auth(&mut self, register: bool) {
        self.community.auth_open = true;
        self.community.auth_register = register;
        self.community.auth_error = None;
        self.community.clear_text(Field::AuthPassword);
    }

    pub(crate) fn c_close_auth(&mut self) {
        self.community.auth_open = false;
        self.community.auth_error = None;
        self.community.clear_text(Field::AuthPassword);
    }

    /// A write action needs an account: opens the sign-in card and says why.
    pub(crate) fn c_must_sign_in(&mut self, what: &str) {
        self.c_open_auth(false);
        self.community
            .set_notice(NoticeTone::Info, format!("Sign in to {what}."));
    }

    pub(crate) fn c_dismiss_notice(&mut self) {
        self.community.notice = None;
    }

    /// Switches the Community page's top-level tab and loads what it shows.
    pub(crate) fn c_go_tab(&mut self, tab: Tab) {
        if tab == Tab::Moderation && !self.community.staff() {
            return;
        }
        self.community.tab = tab;
        match tab {
            Tab::Feed => {
                if !self.community.feed_loaded && !self.community.feed_loading {
                    self.c_load_feed(false);
                }
            }
            Tab::Notifications => {
                if self.community.config.token.is_some() {
                    self.community.notifications_loaded = false;
                    self.c_load_notifications();
                }
            }
            Tab::Safety => {
                if self.community.config.token.is_some() {
                    self.c_load_safety();
                }
            }
            Tab::Moderation => self.c_mod_refresh(),
        }
    }

    pub(crate) fn c_relation(&mut self, id: &str, op: RelationOp, on: bool) {
        let id_owned = id.to_string();
        let id_worker = id_owned.clone();
        self.community.spawn(move |client| Ev::Relation {
            id: id_owned,
            op,
            on,
            result: match op {
                RelationOp::Block => client.set_block(&id_worker, on),
                RelationOp::Mute => client.set_mute(&id_worker, on),
            },
        });
    }

    pub(crate) fn c_start_profile_edit(&mut self) {
        let Some(view) = &self.community.open_profile else {
            return;
        };
        let display = view.profile.display_name.clone();
        let bio = view.profile.bio.clone();
        self.community
            .texts
            .insert(Field::ProfileDisplay, LineEdit::new(display, Field::ProfileDisplay.max(), 48));
        self.community
            .texts
            .insert(Field::ProfileBio, LineEdit::new(bio, Field::ProfileBio.max(), 48));
        self.community.profile_editing = true;
    }

    pub(crate) fn c_save_profile(&mut self) {
        let display = self.community.text_value(Field::ProfileDisplay).trim().to_string();
        let bio = self.community.text_value(Field::ProfileBio).trim().to_string();
        self.community.spawn(move |client| {
            Ev::UpdatedProfile(client.update_me(Some(&display), Some(&bio)))
        });
    }

    pub(crate) fn c_open_report(
        &mut self,
        target_kind: TargetKind,
        target_id: &str,
        target_label: String,
        excerpt: String,
    ) {
        if self.community.me.is_none() {
            self.c_must_sign_in("report content");
            return;
        }
        self.community.clear_area(AreaField::ReportDetails);
        self.community.report = Some(ReportForm {
            target_kind,
            target_id: target_id.to_string(),
            target_label,
            excerpt,
            reason: None,
            sending: false,
            error: None,
        });
    }

    pub(crate) fn c_report_submit(&mut self) {
        let (target_kind, target_id, reason) = match self.community.report.as_ref() {
            Some(form) if !form.sending => match form.reason {
                Some(reason) => (form.target_kind, form.target_id.clone(), reason),
                None => {
                    if let Some(form) = self.community.report.as_mut() {
                        form.error = Some("Choose the reason that fits best.".into());
                    }
                    return;
                }
            },
            _ => return,
        };
        let details = self.community.area_value(AreaField::ReportDetails).trim().to_string();
        let draft = ReportDraft {
            target_kind,
            target_id,
            reason,
            details,
        };
        if let Some(form) = self.community.report.as_mut() {
            form.sending = true;
            form.error = None;
        }
        self.community.spawn(move |client| Ev::Reported(client.file_report(&draft)));
    }

    // ---- notifications and safety -----------------------------------------------------------

    pub(crate) fn c_load_notifications(&mut self) {
        if self.community.config.token.is_none() || self.community.notifications_loading {
            return;
        }
        self.community.notifications_loading = true;
        self.community
            .spawn(|client| Ev::Notifications(client.notifications()));
    }

    pub(crate) fn c_mark_notifications_read(&mut self) {
        if self.community.notifications_unread == 0 && self.community.notifications.iter().all(|n| n.read) {
            return;
        }
        self.community
            .spawn(|client| Ev::NotificationsRead(client.mark_notifications_read()));
    }

    pub(crate) fn c_load_safety(&mut self) {
        if self.community.config.token.is_none() {
            return;
        }
        self.community.safety_loaded = true;
        self.community.spawn(|client| Ev::MyReports(client.my_reports()));
        self.community.spawn(|client| Ev::MyActions(client.my_actions()));
        self.community.spawn(|client| Ev::MyAppeals(client.my_appeals()));
    }

    pub(crate) fn c_file_appeal(&mut self) {
        let Some(action_id) = self.community.appeal_for.clone() else {
            return;
        };
        let body = self.community.area_value(AreaField::AppealBody).trim().to_string();
        if body.chars().count() < 10 {
            self.community.set_notice(
                NoticeTone::Warn,
                "Tell the reviewer why this action should be reconsidered (at least 10 characters).",
            );
            return;
        }
        self.community.spawn(move |client| {
            Ev::AppealFiled(client.file_appeal(&AppealDraft { action_id, body }))
        });
    }

    // ---- moderation dashboard ---------------------------------------------------------------

    /// Loads the overview and the open moderation section.
    pub(crate) fn c_mod_refresh(&mut self) {
        if !self.community.staff() {
            return;
        }
        self.community.mod_loading = true;
        self.community.mod_last = Some(Instant::now());
        self.community.mod_dirty = false;
        self.community.spawn(|client| Ev::ModOverview(client.mod_overview()));
        self.c_mod_load_tab();
    }

    fn c_mod_refresh_overview(&mut self) {
        if !self.community.staff() {
            return;
        }
        self.community.mod_last = Some(Instant::now());
        self.community.spawn(|client| Ev::ModOverview(client.mod_overview()));
    }

    pub(crate) fn c_mod_load_tab(&mut self) {
        if !self.community.staff() {
            return;
        }
        match self.community.mod_tab {
            ModTab::Overview => {}
            ModTab::Queue => self.community.spawn(|client| Ev::ModQueue(client.mod_queue())),
            ModTab::Reports => {
                self.community
                    .spawn(|client| Ev::ModReports(client.mod_reports(true)));
            }
            ModTab::Users => {
                let q = self.community.text_value(Field::ModUserSearch).trim().to_string();
                self.community.spawn(move |client| Ev::ModUsers(client.mod_users(&q)));
            }
            ModTab::Appeals => self.community.spawn(|client| Ev::ModAppeals(client.mod_appeals())),
            ModTab::Audit => {
                self.community
                    .spawn(|client| Ev::ModAudit(client.audit(100)));
            }
            ModTab::Evidence => {
                if self.community.admin() {
                    self.community
                        .spawn(|client| Ev::ModEvidence(client.evidence_list()));
                }
            }
        }
    }

    /// Switching moderation sections: clears the previous error and loads the new section.
    pub(crate) fn c_mod_set_tab(&mut self, tab: ModTab) {
        self.community.mod_tab = tab;
        self.community.mod_error = None;
        self.community.mod_verify = None;
        if tab != ModTab::Evidence {
            self.community.mod_evidence_view = None;
        }
        if self.community.mod_overview.is_none() {
            self.c_mod_refresh_overview();
        }
        self.c_mod_load_tab();
    }

    /// Picks the report the decision panel acts on.
    /// Picks a moderation queue item; the reason field is shared for the decision.
    pub(crate) fn c_mod_select_queue_item(&mut self, id: &str) {
        self.community.mod_queue_selected = Some(id.to_string());
    }

    pub(crate) fn c_mod_select_report(&mut self, id: &str) {
        let profile = self
            .community
            .mod_reports
            .iter()
            .find(|r| r.id == id)
            .is_some_and(|r| r.target_kind == TargetKind::Profile);
        self.community.mod_report_selected = Some(id.to_string());
        if profile && matches!(self.community.mod_report_action.as_str(), "approve" | "remove") {
            self.community.mod_report_action = "dismiss".into();
        }
    }

    pub(crate) fn c_mod_set_report_action(&mut self, action: &'static str) {
        let profile = self
            .community
            .mod_report_selected
            .as_ref()
            .and_then(|id| self.community.mod_reports.iter().find(|r| &r.id == id))
            .is_some_and(|r| r.target_kind == TargetKind::Profile);
        if profile && matches!(action, "approve" | "remove") {
            return;
        }
        self.community.mod_report_action = action.to_string();
    }

    pub(crate) fn c_mod_select_user(&mut self, id: &str) {
        self.community.mod_user_selected = Some(id.to_string());
    }

    pub(crate) fn c_mod_select_appeal(&mut self, id: &str) {
        self.community.mod_appeal_selected = Some(id.to_string());
        self.community.clear_area(AreaField::ModAppealExplanation);
    }

    /// Runs the users search from its box.
    pub(crate) fn c_mod_search_users(&mut self) {
        if !self.community.staff() {
            return;
        }
        self.community.mod_users_loaded = false;
        let q = self.community.text_value(Field::ModUserSearch).trim().to_string();
        self.community.spawn(move |client| Ev::ModUsers(client.mod_users(&q)));
    }

    /// Puts a username into the staff-role box.
    pub(crate) fn c_mod_fill_role(&mut self, username: &str) {
        self.community.texts.insert(
            Field::ModRoleUsername,
            LineEdit::new(username.to_string(), Field::ModRoleUsername.max(), 32),
        );
    }

    /// After a moderator action: reload the counts and the visible section, and let the feed
    /// catch up through its deferred refresh.
    fn c_mod_after_change(&mut self) {
        self.community.feed_dirty = true;
        self.c_mod_refresh();
    }

    pub(crate) fn c_queue_decide(&mut self, item: &QueueItem, action: &'static str) {
        let reason = self.community.text_value(Field::ModQueueReason).trim().to_string();
        if action != "approve" && reason.chars().count() < 3 {
            self.community.set_notice(
                NoticeTone::Warn,
                "Give a reason (at least 3 characters) in the decision reason field first.",
            );
            return;
        }
        let kind = item.kind;
        let id = item.id.clone();
        let what = match action {
            "approve" => "Approved and published.",
            "remove" => "Removed from the community.",
            "block" => "Blocked by a moderator; the author sees it was not published.",
            "escalate" => "Escalated to the safety queue; evidence is held.",
            _ => "Decision recorded.",
        };
        self.community.spawn(move |client| Ev::ModDid {
            what,
            clear: vec![Field::ModQueueReason],
            clear_area: None,
            result: client.decide_queue(kind, &id, action, &reason),
        });
    }

    pub(crate) fn c_mod_claim_report(&mut self, id: &str) {
        let id = id.to_string();
        self.community.spawn(move |client| Ev::ModDid {
            what: "Report claimed for review.",
            clear: Vec::new(),
            clear_area: None,
            result: client.claim_report(&id),
        });
    }

    pub(crate) fn c_mod_resolve_report(&mut self, report: &ModReport) {
        let action = self.community.mod_report_action.clone();
        if matches!(report.target_kind, TargetKind::Profile) && matches!(action.as_str(), "approve" | "remove") {
            self.community.set_notice(
                NoticeTone::Warn,
                "Profiles can be warned, suspended, banned, escalated or dismissed, not approved or removed.",
            );
            return;
        }
        let reason = self.community.text_value(Field::ModReportReason).trim().to_string();
        if !matches!(action.as_str(), "dismiss" | "approve") && reason.chars().count() < 3 {
            self.community.set_notice(
                NoticeTone::Warn,
                "Give a short reason (at least 3 characters) for this action.",
            );
            return;
        }
        let hours = if action == "suspend" {
            let raw = self.community.text_value(Field::ModReportHours);
            match raw.trim().parse::<u32>() {
                Ok(h) if (1..=720).contains(&h) => Some(h),
                _ => {
                    self.community.set_notice(
                        NoticeTone::Warn,
                        "Enter how many hours to suspend the account (1 to 720).",
                    );
                    return;
                }
            }
        } else {
            None
        };
        let id = report.id.clone();
        let body = ResolveReport {
            action: action.clone(),
            reason,
            hours,
        };
        let what = match action.as_str() {
            "dismiss" => "Report dismissed; no rule was broken.",
            "approve" => "Content approved and published.",
            "remove" => "Content removed and the report closed.",
            "warn" => "Warning sent to the account and the report closed.",
            "suspend" => "Account suspended and the report closed.",
            "ban" => "Account banned and the report closed.",
            "escalate" => "Escalated with an evidence snapshot held for administrators.",
            _ => "Report closed.",
        };
        self.community.spawn(move |client| Ev::ModDid {
            what,
            clear: vec![Field::ModReportReason, Field::ModReportHours],
            clear_area: None,
            result: client.resolve_report(&id, &body).map(|_| ()),
        });
    }

    pub(crate) fn c_mod_user_action(&mut self, action: &'static str) {
        let Some(id) = self.community.mod_user_selected.clone() else {
            return;
        };
        let reason = self.community.text_value(Field::ModUserReason).trim().to_string();
        if reason.chars().count() < 3 {
            self.community.set_notice(
                NoticeTone::Warn,
                "Give a short reason (at least 3 characters) for this action.",
            );
            return;
        }
        let hours = if action == "suspend" {
            let raw = self.community.text_value(Field::ModUserHours);
            match raw.trim().parse::<u32>() {
                Ok(h) if (1..=720).contains(&h) => Some(h),
                _ => {
                    self.community.set_notice(
                        NoticeTone::Warn,
                        "Enter how many hours to suspend the account (1 to 720).",
                    );
                    return;
                }
            }
        } else {
            None
        };
        let body = UserAction {
            user_id: id.clone(),
            action: action.to_string(),
            reason,
            hours,
        };
        let what = match action {
            "warn" => "Warning sent.",
            "suspend" => "Account suspended.",
            "ban" => "Account banned.",
            "restore" => "Account restored to active.",
            "note" => "Note added to the account's moderation record.",
            _ => "Account updated.",
        };
        self.community.spawn(move |client| Ev::ModDid {
            what,
            clear: vec![Field::ModUserReason, Field::ModUserHours],
            clear_area: None,
            result: client.user_action(&id, &body).map(|_| ()),
        });
    }

    pub(crate) fn c_mod_reverse(&mut self, action_id: &str) {
        let reason = self.community.text_value(Field::ModReverseReason).trim().to_string();
        if reason.chars().count() < 3 {
            self.community.set_notice(
                NoticeTone::Warn,
                "Give a reason (at least 3 characters) before reversing an action.",
            );
            return;
        }
        let action_id = action_id.to_string();
        self.community.spawn(move |client| Ev::ModDid {
            what: "Action reversed (a second moderator reviewed it).",
            clear: vec![Field::ModReverseReason],
            clear_area: None,
            result: client.reverse_action(&action_id, &reason),
        });
    }

    pub(crate) fn c_mod_claim_appeal(&mut self, id: &str) {
        let id = id.to_string();
        self.community.spawn(move |client| Ev::ModDid {
            what: "Appeal claimed for review.",
            clear: Vec::new(),
            clear_area: None,
            result: client.claim_appeal(&id).map(|_| ()),
        });
    }

    pub(crate) fn c_mod_decide_appeal(&mut self, id: &str, decision: &'static str) {
        let explanation = self
            .community
            .area_value(AreaField::ModAppealExplanation)
            .trim()
            .to_string();
        if explanation.chars().count() < 5 {
            self.community.set_notice(
                NoticeTone::Warn,
                "Explain the decision for the audit record (at least 5 characters).",
            );
            return;
        }
        let id = id.to_string();
        let what = match decision {
            "overturn" => "Appeal overturned: the original action is reversed and the account notified.",
            _ => "Appeal upheld: the original action stands and the account is notified.",
        };
        let body = AppealDecision {
            decision: decision.to_string(),
            explanation,
        };
        self.community.spawn(move |client| Ev::ModDid {
            what,
            clear: Vec::new(),
            clear_area: Some(AreaField::ModAppealExplanation),
            result: client.decide_appeal(&id, &body).map(|_| ()),
        });
    }

    pub(crate) fn c_mod_set_role(&mut self, username: &str, role: Role) {
        let username = username.to_string();
        let what = match role {
            Role::User => "Staff role removed; the account is a member again.",
            Role::Moderator => "The account is now a moderator.",
            Role::Administrator => "The account is now an administrator.",
        };
        self.community.spawn(move |client| Ev::ModDid {
            what,
            clear: Vec::new(),
            clear_area: None,
            result: client.set_role(&username, role).map(|_| ()),
        });
    }

    pub(crate) fn c_mod_verify_audit(&mut self) {
        self.community.mod_verify = None;
        self.community
            .spawn(|client| Ev::ModAuditVerify(client.verify_audit()));
    }

    pub(crate) fn c_mod_view_evidence(&mut self, id: &str) {
        let id = id.to_string();
        self.community.spawn(move |client| Ev::ModEvidenceGot {
            id: id.clone(),
            result: client.evidence_get(&id),
        });
    }

    // ---- answers from workers ---------------------------------------------------------------

    /// Polls the worker channel, handles what arrived and triggers deferred refreshes. Called
    /// from `Launcher::drain` every 80 ms; returns whether anything changed on screen.
    pub(crate) fn community_poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((epoch, ev)) = self.community.rx.try_recv() {
            if epoch != self.community.epoch {
                continue;
            }
            changed = true;
            self.community_handle(ev);
        }
        let now = Instant::now();
        if self.page == Page::Community {
            // A live event touched the feed: refresh it once things settle and the feed is what
            // the player is looking at.
            let on_feed = self.community.tab == Tab::Feed
                && self.community.open_post.is_none()
                && self.community.open_profile.is_none()
                && !self.community.composer_open;
            if on_feed
                && self.community.feed_dirty
                && !self.community.feed_loading
                && self.community.online()
                && self
                    .community
                    .feed_last
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(900))
            {
                self.c_load_feed(false);
                changed = true;
            }
            // Comments or reactions on the open post changed elsewhere: refresh it quietly.
            if self.community.tab == Tab::Feed
                && self.community.open_profile.is_none()
                && self.community.post_dirty
                && self.community.open_post.is_some()
                && self
                    .community
                    .post_last
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(800))
            {
                if let Some(id) = self.community.open_post.as_ref().map(|p| p.id.clone()) {
                    self.c_refresh_post(&id);
                }
                changed = true;
            }
            // The moderation queue moved: refresh the dashboard if it is open.
            if self.community.tab == Tab::Moderation
                && self.community.staff()
                && self.community.mod_dirty
                && self
                    .community
                    .mod_last
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(600))
            {
                self.c_mod_refresh();
                changed = true;
            }
        }
        let _ = now;
        changed
    }

    fn community_handle(&mut self, ev: Ev) {
        match ev {
            Ev::Health(result) => {
                self.community.health_checking = false;
                match result {
                    Ok(h) => {
                        let moderation = h.moderation;
                        let registrations = h.registrations;
                        let ok = h.ok;
                        self.community.health_error = None;
                        self.community.health = Some(h);
                        if !ok {
                            self.community.health = None;
                            self.community.health_error =
                                Some("The server answered, but reported it is not healthy.".into());
                            return;
                        }
                        self.community.notice = None;
                        if !moderation {
                            self.community.set_notice(
                                NoticeTone::Warn,
                                "Connected, but this server reports automated moderation is not enabled. Posts are not being checked.",
                            );
                        } else if !registrations && self.community.me.is_none() {
                            self.community.set_notice(
                                NoticeTone::Info,
                                "Connected. This server has registrations closed; sign in with an existing account.",
                            );
                        }
                        if self.community.client.is_some() && self.community.sse_stop.is_none() {
                            self.community.restart_sse();
                        }
                        if self.community.config.token.is_some() && self.community.me.is_none() {
                            self.c_load_me();
                        }
                        self.community.feed_loaded = false;
                        self.c_load_feed(false);
                        if self.community.config.token.is_some() {
                            self.community.notifications_loaded = false;
                            self.c_load_notifications();
                        }
                        if self.community.tab == Tab::Moderation && self.community.staff() {
                            self.c_mod_refresh();
                        }
                    }
                    Err(e) => {
                        self.community.health = None;
                        self.community.health_error = Some(e.message);
                        self.community.sse_online = false;
                        self.community.sse_error = None;
                    }
                }
            }
            Ev::Me(result) => {
                self.community.me_checking = false;
                match result {
                    Ok(profile) => {
                        let staff = profile.role.is_staff();
                        self.community.me = Some(profile);
                        self.community.session_expired = false;
                        self.community.notifications_loaded = false;
                        self.c_load_notifications();
                        // Reactions and own pending content are viewer-specific.
                        self.community.feed_loaded = false;
                        self.c_load_feed(false);
                        if self.community.tab == Tab::Safety {
                            self.c_load_safety();
                        }
                        if self.community.tab == Tab::Moderation && staff {
                            self.c_mod_refresh();
                        }
                    }
                    Err(e) => {
                        let message = self.c_error(e);
                        if self.community.config.token.is_some() {
                            self.community.set_notice(NoticeTone::Warn, message);
                        }
                    }
                }
            }
            Ev::Auth { register, result } => {
                self.community.auth_busy = false;
                match result {
                    Ok(session) => {
                        let username = session.user.username.clone();
                        let staff = session.user.role.is_staff();
                        self.community.config.token = Some(session.token);
                        if let Err(e) = cc::save_config(&self.community.config) {
                            self.community.set_notice(NoticeTone::Warn, e);
                        }
                        self.community.me = Some(session.user);
                        self.community.auth_open = false;
                        self.community.auth_error = None;
                        self.community.session_expired = false;
                        self.community.clear_text(Field::AuthPassword);
                        self.community.rebuild();
                        self.community.restart_sse();
                        self.community.feed_loaded = false;
                        self.community.feed_dirty = false;
                        self.community.notifications_loaded = false;
                        self.community.safety_loaded = false;
                        self.community.set_notice(
                            NoticeTone::Good,
                            if register {
                                format!("Welcome, @{username}. Your account is ready.")
                            } else {
                                format!("Signed in as @{username}.")
                            },
                        );
                        self.c_load_feed(false);
                        self.c_load_notifications();
                        if self.community.tab == Tab::Safety {
                            self.c_load_safety();
                        }
                        if self.community.tab == Tab::Moderation {
                            if staff {
                                self.c_mod_refresh();
                            } else {
                                self.community.tab = Tab::Feed;
                            }
                        }
                    }
                    Err(e) => {
                        self.community.auth_error = Some(e.message);
                    }
                }
            }
            Ev::Feed { append, result } => {
                self.community.feed_loading = false;
                self.community.feed_last = Some(Instant::now());
                self.community.feed_dirty = false;
                match result {
                    Ok(page) => {
                        self.community.feed_loaded = true;
                        self.community.feed_error = None;
                        if append {
                            for post in page.posts {
                                if let Some(existing) =
                                    self.community.feed.iter_mut().find(|p| p.id == post.id)
                                {
                                    *existing = post;
                                } else {
                                    self.community.feed.push(post);
                                }
                            }
                        } else {
                            self.community.feed = page.posts;
                        }
                        self.community.next_cursor = page.next_cursor;
                    }
                    Err(e) => {
                        let message = self.c_error(e);
                        if append {
                            self.community.set_notice(NoticeTone::Danger, message);
                        } else {
                            self.community.feed_error = Some(message);
                        }
                    }
                }
            }
            Ev::Post { id, result } => {
                let requested = self.community.post_requested.as_deref() == Some(id.as_str());
                if requested {
                    self.community.post_requested = None;
                    self.community.post_loading = false;
                }
                match result {
                    Ok(view) => {
                        let is_open = self
                            .community
                            .open_post
                            .as_ref()
                            .is_some_and(|p| p.id == view.id);
                        if requested || is_open {
                            self.community.open_post = Some(view.clone());
                        }
                        if let Some(existing) =
                            self.community.feed.iter_mut().find(|p| p.id == view.id)
                        {
                            *existing = view;
                        }
                    }
                    Err(e) => {
                        let message = self.c_error(e);
                        if requested {
                            self.community.open_post = None;
                            self.community.set_notice(NoticeTone::Danger, message);
                        }
                    }
                }
            }
            Ev::Comments { post_id, result } => {
                self.community.comments_loading = false;
                if self.community.comments_for.as_deref() == Some(post_id.as_str()) {
                    match result {
                        Ok(list) => self.community.comments = list,
                        Err(e) => {
                            let message = self.c_error(e);
                            self.community.set_notice(NoticeTone::Danger, message);
                        }
                    }
                }
            }
            Ev::CreatedPost(result) => {
                self.community.post_submitting = false;
                match result {
                    Ok(post) => {
                        let state = post.state;
                        let reason = post
                            .moderation
                            .as_ref()
                            .map(|m| m.public_reason.clone())
                            .unwrap_or_else(|| "Automated moderation held it back.".into());
                        match state {
                            ContentState::Published => self
                                .community
                                .set_notice(NoticeTone::Good, "Published to the community."),
                            ContentState::Pending => self.community.set_notice(
                                NoticeTone::Warn,
                                "Posted, but held for review before it appears in the feed.",
                            ),
                            ContentState::Blocked => self.community.set_notice(
                                NoticeTone::Danger,
                                format!("Not published: {reason}"),
                            ),
                            _ => {}
                        }
                        self.community.composer_open = false;
                        self.community.compose_attachment = None;
                        for f in [
                            Field::PostTitle,
                            Field::ServerName,
                            Field::ServerAddress,
                            Field::ServerVersion,
                            Field::ServerPlayers,
                            Field::ServerMods,
                            Field::ServerRegion,
                            Field::ServerDescription,
                            Field::LfgPlayers,
                            Field::LfgVersion,
                            Field::LfgMods,
                            Field::LfgSchedule,
                            Field::LfgRegion,
                            Field::LfgDescription,
                        ] {
                            self.community.clear_text(f);
                        }
                        self.community.clear_area(AreaField::PostBody);
                        self.community.tab = Tab::Feed;
                        self.community.feed_dirty = true;
                        self.c_open_post(&post.id);
                        // The freshly created post is the one just requested; keep its view.
                        if self.community.open_post.is_none() {
                            self.community.open_post = Some(post);
                        }
                    }
                    Err(e) => {
                        let message = self.c_error(e);
                        self.community.set_notice(NoticeTone::Danger, message);
                    }
                }
            }
            Ev::EditedPost(result) => match result {
                Ok(post) => {
                    let state = post.state;
                    let reason = post
                        .moderation
                        .as_ref()
                        .map(|m| m.public_reason.clone())
                        .unwrap_or_else(|| "The edit needs another look.".into());
                    self.community.editing_post = false;
                    self.community.open_post = Some(post.clone());
                    if let Some(existing) =
                        self.community.feed.iter_mut().find(|p| p.id == post.id)
                    {
                        *existing = post;
                    }
                    match state {
                        ContentState::Published => self
                            .community
                            .set_notice(NoticeTone::Good, "Changes saved and published."),
                        ContentState::Pending => self.community.set_notice(
                            NoticeTone::Warn,
                            "Changes saved; the edited post is held for review.",
                        ),
                        ContentState::Blocked => self.community.set_notice(
                            NoticeTone::Danger,
                            format!("The edit was not published: {reason}"),
                        ),
                        _ => {}
                    }
                    self.community.feed_dirty = true;
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::DeletedPost { id, result } => match result {
                Ok(()) => {
                    self.community.confirm_delete_post = false;
                    if self.community.open_post.as_ref().is_some_and(|p| p.id == id) {
                        self.community.open_post = None;
                        self.community.comments.clear();
                        self.community.comments_for = None;
                    }
                    self.community.feed.retain(|p| p.id != id);
                    self.community.feed_dirty = true;
                    self.community
                        .set_notice(NoticeTone::Good, "Post deleted.");
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::CreatedComment { post_id, result } => match result {
                Ok(comment) => {
                    let state = comment.state;
                    let id = comment.id.clone();
                    self.community.clear_area(AreaField::CommentBody);
                    self.community.reply_to = None;
                    self.community.set_notice(
                        match state {
                            ContentState::Published => NoticeTone::Good,
                            _ => NoticeTone::Warn,
                        },
                        match state {
                            ContentState::Published => "Comment posted.",
                            ContentState::Pending => "Comment posted; it is held for review.",
                            ContentState::Blocked => "The comment was not published after an automated check.",
                            _ => "Comment saved.",
                        },
                    );
                    self.c_refresh_post(&post_id);
                    let _ = id;
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::EditedComment { post_id, result } => match result {
                Ok(_) => {
                    self.community.editing_comment = None;
                    self.community.clear_area(AreaField::CommentBody);
                    self.community
                        .set_notice(NoticeTone::Good, "Comment updated.");
                    self.c_refresh_post(&post_id);
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::DeletedComment { post_id, id, result } => match result {
                Ok(()) => {
                    self.community.confirm_delete_comment = None;
                    self.community.comments.retain(|c| c.id != id);
                    self.community.set_notice(NoticeTone::Good, "Comment deleted.");
                    self.c_refresh_post(&post_id);
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::Reacted { kind, id, result } => match result {
                Ok(r) => match kind {
                    TargetKind::Post => {
                        if let Some(post) = self.community.open_post.as_mut().filter(|p| p.id == id) {
                            post.reactions = r.reactions.clone();
                            post.my_reaction = r.my_reaction;
                            post.score = r.score;
                        }
                        if let Some(post) = self.community.feed.iter_mut().find(|p| p.id == id) {
                            post.reactions = r.reactions;
                            post.my_reaction = r.my_reaction;
                            post.score = r.score;
                        }
                    }
                    TargetKind::Comment => {
                        if let Some(comment) =
                            self.community.comments.iter_mut().find(|c| c.id == id)
                        {
                            comment.reactions = r.reactions;
                            comment.my_reaction = r.my_reaction;
                            comment.score = r.score;
                        }
                    }
                    TargetKind::Profile => {}
                },
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::Uploaded(result) => {
                self.community.uploading = false;
                match result {
                    Ok(attachment) => {
                        self.community.set_notice(
                            NoticeTone::Good,
                            format!(
                                "Image uploaded ({}×{}). A moderator reviews images before they appear with a post.",
                                attachment.width, attachment.height
                            ),
                        );
                        self.community.compose_attachment = Some(attachment);
                    }
                    Err(message) => {
                        self.community.set_notice(NoticeTone::Danger, message);
                    }
                }
            }
            Ev::Attachment { id, result } => {
                self.community.attachment_fetching.remove(&id);
                if result.is_err() {
                    self.community.attachment_failed.insert(id);
                }
            }
            Ev::Profile { username, result } => {
                self.community.profile_loading = false;
                if self.community.profile_requested.as_deref() == Some(username.as_str()) {
                    self.community.profile_requested = None;
                    match result {
                        Ok(view) => self.community.open_profile = Some(view),
                        Err(e) => {
                            let message = self.c_error(e);
                            self.community.set_notice(NoticeTone::Danger, message);
                        }
                    }
                }
            }
            Ev::Relation { id, op, on, result } => match result {
                Ok(relation) => {
                    if let Some(view) = self.community.open_profile.as_mut().filter(|v| v.profile.id == id) {
                        view.blocked = relation.blocked;
                        view.muted = relation.muted;
                    }
                    if self.community.me.as_ref().is_some_and(|m| m.id == id) {
                        // never about oneself; server would refuse.
                    }
                    let message = match (op, on) {
                        (RelationOp::Block, true) => {
                            "Blocked. Their posts are hidden from you and yours from them."
                        }
                        (RelationOp::Block, false) => "Unblocked.",
                        (RelationOp::Mute, true) => {
                            "Muted. Their comments are hidden from you and you won't get their notifications."
                        }
                        (RelationOp::Mute, false) => "Unmuted.",
                    };
                    self.community.set_notice(NoticeTone::Good, message);
                    self.community.feed_dirty = true;
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::Reported(result) => match result {
                Ok(ack) => {
                    self.community.report = None;
                    self.community.clear_area(AreaField::ReportDetails);
                    self.community.set_notice(
                        NoticeTone::Good,
                        format!("Report received (reference {}). {}", ack.id, ack.message),
                    );
                    if self.community.tab == Tab::Safety {
                        self.community.safety_loaded = false;
                        self.c_load_safety();
                    }
                }
                Err(e) => {
                    if e.session() {
                        let message = self.c_error(e);
                        self.community.report = None;
                        self.community.set_notice(NoticeTone::Warn, message);
                    } else if let Some(form) = self.community.report.as_mut() {
                        form.sending = false;
                        form.error = Some(e.message);
                    }
                }
            },
            Ev::MyReports(result) => match result {
                Ok(list) => self.community.my_reports = list,
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::MyActions(result) => match result {
                Ok(list) => self.community.my_actions = list,
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::MyAppeals(result) => match result {
                Ok(list) => self.community.my_appeals = list,
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::AppealFiled(result) => match result {
                Ok(appeal) => {
                    self.community.appeal_for = None;
                    self.community.clear_area(AreaField::AppealBody);
                    self.community.set_notice(
                        NoticeTone::Good,
                        format!(
                            "Appeal {} submitted. A different moderator reviews it where possible.",
                            appeal.id
                        ),
                    );
                    self.c_load_safety();
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::Notifications(result) => {
                self.community.notifications_loading = false;
                match result {
                    Ok(list) => {
                        self.community.notifications_unread =
                            list.iter().filter(|n| !n.read).count() as u32;
                        self.community.notifications = list;
                        self.community.notifications_loaded = true;
                    }
                    Err(e) => {
                        let message = self.c_error(e);
                        self.community.set_notice(NoticeTone::Danger, message);
                    }
                }
            }
            Ev::NotificationsRead(result) => match result {
                Ok(()) => {
                    for n in self.community.notifications.iter_mut() {
                        n.read = true;
                    }
                    self.community.notifications_unread = 0;
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::UpdatedProfile(result) => match result {
                Ok(profile) => {
                    self.community.me = Some(profile.clone());
                    if let Some(view) = self.community.open_profile.as_mut() {
                        view.profile = profile;
                    }
                    self.community.profile_editing = false;
                    self.community
                        .set_notice(NoticeTone::Good, "Profile updated.");
                }
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::ModOverview(result) => {
                self.community.mod_loading = false;
                match result {
                    Ok(overview) => {
                        if overview.health.ok {
                            self.community.health = Some(overview.health.clone());
                        }
                        self.community.mod_overview = Some(overview);
                        self.community.mod_error = None;
                    }
                    Err(e) => {
                        if e.session() {
                            let message = self.c_error(e);
                            self.community.set_notice(NoticeTone::Warn, message);
                        } else {
                            self.community.mod_error = Some(e.message);
                        }
                    }
                }
            }
            Ev::ModQueue(result) => match result {
                Ok(list) => {
                    self.community.mod_queue = list;
                    if self.community.mod_tab == ModTab::Queue {
                        self.community.mod_error = None;
                    }
                }
                Err(e) => self.mod_list_error(e),
            },
            Ev::ModReports(result) => match result {
                Ok(list) => {
                    let selected = self.community.mod_report_selected.clone();
                    if selected.as_ref().is_none_or(|id| !list.iter().any(|r| &r.id == id)) {
                        self.community.mod_report_selected = list
                            .iter()
                            .find(|r| {
                                matches!(
                                    r.status,
                                    ReportStatus::Received | ReportStatus::Reviewing | ReportStatus::Escalated
                                )
                            })
                            .or_else(|| list.first())
                            .map(|r| r.id.clone());
                    }
                    if let Some(selected) = &self.community.mod_report_selected {
                        if let Some(report) = list.iter().find(|r| &r.id == selected) {
                            if matches!(report.target_kind, TargetKind::Profile)
                                && matches!(self.community.mod_report_action.as_str(), "approve" | "remove")
                            {
                                self.community.mod_report_action = "dismiss".into();
                            }
                        }
                    }
                    self.community.mod_reports = list;
                    if self.community.mod_tab == ModTab::Reports {
                        self.community.mod_error = None;
                    }
                }
                Err(e) => self.mod_list_error(e),
            },
            Ev::ModUsers(result) => {
                self.community.mod_users_loaded = true;
                match result {
                    Ok(list) => {
                        if self
                            .community
                            .mod_user_selected
                            .as_ref()
                            .is_none_or(|id| !list.iter().any(|u| &u.id == id))
                        {
                            self.community.mod_user_selected = None;
                        }
                        self.community.mod_users = list;
                        if self.community.mod_tab == ModTab::Users {
                            self.community.mod_error = None;
                        }
                    }
                    Err(e) => self.mod_list_error(e),
                }
            }
            Ev::ModAppeals(result) => match result {
                Ok(list) => {
                    if self
                        .community
                        .mod_appeal_selected
                        .as_ref()
                        .is_none_or(|id| !list.iter().any(|a| &a.id == id))
                    {
                        self.community.mod_appeal_selected = list.first().map(|a| a.id.clone());
                    }
                    self.community.mod_appeals = list;
                    if self.community.mod_tab == ModTab::Appeals {
                        self.community.mod_error = None;
                    }
                }
                Err(e) => self.mod_list_error(e),
            },
            Ev::ModAudit(result) => match result {
                Ok(list) => {
                    self.community.mod_audit = list;
                    if self.community.mod_tab == ModTab::Audit {
                        self.community.mod_error = None;
                    }
                }
                Err(e) => self.mod_list_error(e),
            },
            Ev::ModAuditVerify(result) => match result {
                Ok(v) => self.community.mod_verify = Some(Ok(v)),
                Err(e) => {
                    if e.session() {
                        let message = self.c_error(e);
                        self.community.mod_verify = Some(Err(message));
                    } else {
                        self.community.mod_verify = Some(Err(e.message));
                    }
                }
            },
            Ev::ModEvidence(result) => match result {
                Ok(list) => {
                    self.community.mod_evidence = list;
                    if self.community.mod_tab == ModTab::Evidence {
                        self.community.mod_error = None;
                    }
                }
                Err(e) => self.mod_list_error(e),
            },
            Ev::ModEvidenceGot { id, result } => match result {
                Ok(value) => self.community.mod_evidence_view = Some((id, value)),
                Err(e) => {
                    let message = self.c_error(e);
                    self.community.set_notice(NoticeTone::Danger, message);
                }
            },
            Ev::ModDid {
                what,
                clear,
                clear_area,
                result,
            } => match result {
                Ok(()) => {
                    for f in clear {
                        self.community.clear_text(f);
                    }
                    if let Some(area) = clear_area {
                        self.community.clear_area(area);
                    }
                    self.community.set_notice(NoticeTone::Good, what);
                    self.c_mod_after_change();
                }
                Err(e) => {
                    if e.session() {
                        let message = self.c_error(e);
                        self.community.set_notice(NoticeTone::Warn, message);
                    } else {
                        self.community.set_notice(NoticeTone::Danger, e.message);
                    }
                }
            },
            Ev::Sse(signal) => match signal {
                SseSignal::Connected => {
                    self.community.sse_online = true;
                    self.community.sse_error = None;
                }
                SseSignal::Disconnected(message) => {
                    self.community.sse_online = false;
                    self.community.sse_error = Some(message);
                }
                SseSignal::Event(event) => self.community_apply_live(*event),
            },
        }
    }

    fn mod_list_error(&mut self, e: ApiErr) {
        if e.session() {
            let message = self.c_error(e);
            self.community.set_notice(NoticeTone::Warn, message);
        } else {
            self.community.mod_error = Some(e.message);
        }
    }

    /// Live updates from the SSE stream: feed, open post, notifications and the moderation
    /// dashboard stay current without polling.
    fn community_apply_live(&mut self, event: LiveEvent) {
        match event {
            LiveEvent::PostCreated(post) => {
                let visible_in_feed = self.community.feed_category.is_none_or(|c| c == post.category)
                    && self.community.tab == Tab::Feed
                    && self.community.open_post.is_none()
                    && self.community.open_profile.is_none()
                    && matches!(post.state, ContentState::Published);
                if visible_in_feed {
                    if let Some(existing) =
                        self.community.feed.iter_mut().find(|p| p.id == post.id)
                    {
                        *existing = post.clone();
                    } else if self.community.text_value(Field::FeedSearch).trim().is_empty()
                        && self.community.feed_sort == Sort::Newest
                    {
                        self.community.feed.insert(0, post.clone());
                    } else {
                        self.community.feed_dirty = true;
                    }
                }
                if self.community.open_post.as_ref().is_some_and(|p| p.id == post.id) {
                    self.community.open_post = Some(post);
                }
            }
            LiveEvent::PostUpdated(post) => {
                if let Some(existing) = self.community.feed.iter_mut().find(|p| p.id == post.id) {
                    *existing = post.clone();
                }
                if self.community.open_post.as_ref().is_some_and(|p| p.id == post.id) {
                    self.community.open_post = Some(post);
                }
            }
            LiveEvent::PostDeleted { id } => {
                self.community.feed.retain(|p| p.id != id);
                if self.community.open_post.as_ref().is_some_and(|p| p.id == id) {
                    self.community.open_post = None;
                    self.community.comments.clear();
                    self.community.comments_for = None;
                    self.community.post_requested = None;
                    self.community.set_notice(NoticeTone::Info, "That post was removed.");
                }
                if let Some(view) = self.community.open_profile.as_mut() {
                    view.posts.retain(|p| p.id != id);
                }
            }
            LiveEvent::CommentCreated(comment) => {
                if comment.state.is_public() {
                    if self.community.open_post.as_ref().is_some_and(|p| p.id == comment.post_id)
                        && self.community.comments_for.as_deref() == Some(comment.post_id.as_str())
                        && !self.community.comments.iter().any(|c| c.id == comment.id)
                    {
                        self.community.comments.push(comment);
                        if let Some(post) = self.community.open_post.as_mut() {
                            post.comment_count = post.comment_count.saturating_add(1);
                            post.score = post.score.saturating_add(1);
                        }
                    }
                    self.community.feed_dirty = true;
                }
            }
            LiveEvent::CommentUpdated(comment) => {
                if let Some(existing) =
                    self.community.comments.iter_mut().find(|c| c.id == comment.id)
                {
                    *existing = comment;
                }
            }
            LiveEvent::CommentDeleted { post_id, id } => {
                if self.community.open_post.as_ref().is_some_and(|p| p.id == post_id) {
                    if let Some(pos) = self.community.comments.iter().position(|c| c.id == id) {
                        let removed = self.community.comments.remove(pos);
                        if removed.state.is_public() {
                            if let Some(post) = self.community.open_post.as_mut() {
                                post.comment_count = post.comment_count.saturating_sub(1);
                                post.score = post.score.saturating_sub(1);
                            }
                        }
                    }
                    self.community.post_dirty = true;
                }
                self.community.feed_dirty = true;
            }
            LiveEvent::ReactionUpdated { post_id, score } => {
                if let Some(post) = self.community.open_post.as_mut().filter(|p| p.id == post_id) {
                    post.score = score;
                }
                if let Some(post) = self.community.feed.iter_mut().find(|p| p.id == post_id) {
                    post.score = score;
                }
            }
            LiveEvent::Notification(notification) => {
                if !self.community.notifications.iter().any(|n| n.id == notification.id) {
                    if !notification.read {
                        self.community.notifications_unread =
                            self.community.notifications_unread.saturating_add(1);
                    }
                    if !matches!(notification.kind, NotificationKind::Reply | NotificationKind::Reaction) {
                        self.community.set_notice(NoticeTone::Info, notification.text.clone());
                    }
                    self.community.notifications.insert(0, notification);
                    self.community.notifications.truncate(200);
                }
            }
            LiveEvent::ModerationQueue
            | LiveEvent::ReportUpdated { .. }
            | LiveEvent::AppealUpdated { .. } => {
                self.community.mod_dirty = true;
            }
            LiveEvent::ServerNotice { message } => {
                self.community.set_notice(NoticeTone::Info, message);
            }
        }
    }
}

/// Reads an image picked for upload, refusing anything over the server's upload cap before a
/// byte goes on the wire.
const UPLOAD_CAP: u64 = 8 * 1024 * 1024;
fn read_upload(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Can't open that image: {e}"))?;
    if !meta.is_file() {
        return Err("Choose an image file.".into());
    }
    if meta.len() > UPLOAD_CAP {
        return Err("That image is larger than 8 MB. Choose a smaller one.".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Can't read that image: {e}"))?;
    if bytes.is_empty() {
        return Err("That file is empty.".into());
    }
    Ok(bytes)
}
