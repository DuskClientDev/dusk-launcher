//! The community's protocol: the types the launcher and the server share, the limits both
//! enforce, and the words the moderation queue uses. No database or network code lives here.
//!
//! Everything a player writes is plain text. The launcher never renders HTML, so there is no
//! markup to sanitise; lengths, control characters and contact details are checked here and
//! again on the server.

use serde::{Deserialize, Serialize};

/// The longest title a post may have.
pub const MAX_TITLE: usize = 120;
/// The longest body a post may have.
pub const MAX_BODY: usize = 4_000;
/// The longest comment.
pub const MAX_COMMENT: usize = 1_200;
/// The longest report explanation or appeal.
pub const MAX_DETAILS: usize = 1_000;
/// The longest bio.
pub const MAX_BIO: usize = 280;
/// The longest display name.
pub const MAX_DISPLAY: usize = 32;
/// The shortest password.
pub const MIN_PASSWORD: usize = 10;
/// The longest password accepted (Argon2 has no need for more, and huge inputs are a DoS).
pub const MAX_PASSWORD: usize = 128;
/// A page of the feed.
pub const PAGE: usize = 20;

/// Now, in Unix milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64)
}

/// A short id: 16 random bytes as hex. The server's ids are opaque to clients.
pub fn new_id() -> String {
    #[cfg(feature = "store")]
    {
        let mut bytes = [0u8; 16];
        if getrandom::fill(&mut bytes).is_ok() {
            return hex(&bytes);
        }
    }
    // The protocol crate is also compiled without `store` (the launcher). It never mints ids,
    // but a deterministic fallback keeps this function total for tests and previews.
    let now = now_ms() as u128;
    let mix = now ^ ((std::process::id() as u128) << 64) ^ (&now as *const _ as usize as u128);
    hex(&mix.to_le_bytes())
}

/// Bytes as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

/// The board's categories. Announcements are written by staff only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Discussions,
    Modding,
    Servers,
    Showcases,
    LookingForGroup,
    Questions,
    Announcements,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Discussions,
        Category::Modding,
        Category::Servers,
        Category::Showcases,
        Category::LookingForGroup,
        Category::Questions,
        Category::Announcements,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Category::Discussions => "discussions",
            Category::Modding => "modding",
            Category::Servers => "servers",
            Category::Showcases => "showcases",
            Category::LookingForGroup => "looking_for_group",
            Category::Questions => "questions",
            Category::Announcements => "announcements",
        }
    }

    pub fn from_slug(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.slug() == value)
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Discussions => "Discussions",
            Category::Modding => "Modding",
            Category::Servers => "Servers",
            Category::Showcases => "Showcases",
            Category::LookingForGroup => "Looking for Group",
            Category::Questions => "Questions",
            Category::Announcements => "Announcements",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Category::Discussions => "Talk about Dusk, Minecraft and what you are building.",
            Category::Modding => "Mods, modpacks, resource packs and shaders.",
            Category::Servers => "Advertise a server or find one to join.",
            Category::Showcases => "Screenshots and creations. Images are reviewed before they appear.",
            Category::LookingForGroup => "Find players for a world, a server or a project.",
            Category::Questions => "Ask for help and answer others.",
            Category::Announcements => "Official Dusk news. Only staff can post here.",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Category::Discussions => "message",
            Category::Modding => "package",
            Category::Servers => "server",
            Category::Showcases => "image",
            Category::LookingForGroup => "user",
            Category::Questions => "info-box",
            Category::Announcements => "star",
        }
    }
}

/// The feed's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Newest,
    Popular,
}

/// What an account may do. The server checks this, never the client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    User,
    Moderator,
    Administrator,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::User => "Member",
            Role::Moderator => "Moderator",
            Role::Administrator => "Administrator",
        }
    }

    pub fn is_staff(self) -> bool {
        self != Role::User
    }

    pub fn is_admin(self) -> bool {
        self == Role::Administrator
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "user" => Some(Role::User),
            "moderator" => Some(Role::Moderator),
            "administrator" => Some(Role::Administrator),
            _ => None,
        }
    }
}

/// The trust ladder. Trust changes rate limits and what is held for review; it never skips the
/// automated checks. Moderator and Administrator are staff levels, set only by an administrator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustLevel {
    #[default]
    New,
    Established,
    Trusted,
    Moderator,
    Administrator,
}

impl TrustLevel {
    pub fn label(self) -> &'static str {
        match self {
            TrustLevel::New => "New",
            TrustLevel::Established => "Established",
            TrustLevel::Trusted => "Trusted",
            TrustLevel::Moderator => "Moderator",
            TrustLevel::Administrator => "Administrator",
        }
    }

    pub fn role(self) -> Role {
        match self {
            TrustLevel::Moderator => Role::Moderator,
            TrustLevel::Administrator => Role::Administrator,
            _ => Role::User,
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "new" => Some(TrustLevel::New),
            "established" => Some(TrustLevel::Established),
            "trusted" => Some(TrustLevel::Trusted),
            "moderator" => Some(TrustLevel::Moderator),
            "administrator" => Some(TrustLevel::Administrator),
            _ => None,
        }
    }
}

/// Whether an account may post. Suspended accounts may read and appeal; banned accounts may
/// read and appeal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    #[default]
    Active,
    Suspended,
    Banned,
}

impl AccountStatus {
    pub fn label(self) -> &'static str {
        match self {
            AccountStatus::Active => "Active",
            AccountStatus::Suspended => "Suspended",
            AccountStatus::Banned => "Banned",
        }
    }

    pub fn can_write(self) -> bool {
        self == AccountStatus::Active
    }
}

/// A piece of content's publication state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentState {
    /// Held for a moderator. Only its author and staff can see it.
    Pending,
    #[default]
    Published,
    /// Refused by automated moderation. Its author sees a generic reason; staff see the verdict.
    Blocked,
    /// Taken down by a moderator.
    Removed,
    /// Deleted by its author.
    Deleted,
}

impl ContentState {
    pub fn is_public(self) -> bool {
        self == ContentState::Published
    }

    pub fn label(self) -> &'static str {
        match self {
            ContentState::Pending => "In review",
            ContentState::Published => "Published",
            ContentState::Blocked => "Not published",
            ContentState::Removed => "Removed",
            ContentState::Deleted => "Deleted",
        }
    }
}

/// What automated moderation decided. The server never bans an account from this decision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModerationOutcome {
    #[default]
    Approve,
    Review,
    Block,
    Escalate,
}

impl ModerationOutcome {
    pub fn label(self) -> &'static str {
        match self {
            ModerationOutcome::Approve => "Approve",
            ModerationOutcome::Review => "Review",
            ModerationOutcome::Block => "Block",
            ModerationOutcome::Escalate => "Escalate",
        }
    }

    /// The content state this decision gives a new post.
    pub fn state(self) -> ContentState {
        match self {
            ModerationOutcome::Approve => ContentState::Published,
            ModerationOutcome::Review => ContentState::Pending,
            ModerationOutcome::Block | ModerationOutcome::Escalate => ContentState::Blocked,
        }
    }

    pub fn severity(self) -> u8 {
        match self {
            ModerationOutcome::Approve => 0,
            ModerationOutcome::Review => 1,
            ModerationOutcome::Block => 2,
            ModerationOutcome::Escalate => 3,
        }
    }
}

/// Why moderation looked at a piece of content. The names are stable; labels are for staff.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModerationCategory {
    SexualContent,
    SexualExploitation,
    Csam,
    Harassment,
    HateSpeech,
    Threats,
    Doxxing,
    Scam,
    Spam,
    MaliciousLink,
    Impersonation,
    InappropriateImage,
    Other,
}

impl ModerationCategory {
    pub fn label(self) -> &'static str {
        match self {
            ModerationCategory::SexualContent => "Sexual content",
            ModerationCategory::SexualExploitation => "Sexual exploitation / grooming",
            ModerationCategory::Csam => "Child sexual abuse material",
            ModerationCategory::Harassment => "Harassment / bullying",
            ModerationCategory::HateSpeech => "Hate speech / discrimination",
            ModerationCategory::Threats => "Threats / violence",
            ModerationCategory::Doxxing => "Personal information",
            ModerationCategory::Scam => "Scam / phishing",
            ModerationCategory::Spam => "Spam / bots",
            ModerationCategory::MaliciousLink => "Malicious link",
            ModerationCategory::Impersonation => "Impersonation",
            ModerationCategory::InappropriateImage => "Image safety",
            ModerationCategory::Other => "Other",
        }
    }

    /// How serious a confirmed match is. Child safety is always highest.
    pub fn weight(self) -> u8 {
        match self {
            ModerationCategory::Csam | ModerationCategory::SexualExploitation => 4,
            ModerationCategory::Threats => 3,
            ModerationCategory::SexualContent
            | ModerationCategory::HateSpeech
            | ModerationCategory::Doxxing
            | ModerationCategory::Scam
            | ModerationCategory::MaliciousLink
            | ModerationCategory::InappropriateImage => 2,
            ModerationCategory::Harassment | ModerationCategory::Impersonation => 1,
            ModerationCategory::Spam | ModerationCategory::Other => 0,
        }
    }
}

/// The decision for one submission. `reasons` are staff-facing and never repeat illegal text;
/// `public_reason` is what the author may see.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Verdict {
    pub outcome: ModerationOutcome,
    pub categories: Vec<ModerationCategory>,
    /// 0..=1. A low-confidence block is downgraded to review.
    pub confidence: f32,
    pub reasons: Vec<String>,
    pub public_reason: Option<String>,
    /// Child-safety or credible-threat handling: the queue sorts these first and the evidence
    /// snapshot is held.
    pub urgent: bool,
    pub evidence_hold: bool,
    /// Automated moderation never restricts an account. Kept explicit so a caller cannot mistake
    /// a content decision for a ban.
    pub account_restriction: Option<AccountRestriction>,
}

impl Verdict {
    /// The publication state this decision gives a new submission.
    pub fn state(&self) -> ContentState {
        self.outcome.state()
    }
}

impl Default for Verdict {
    fn default() -> Self {
        Verdict {
            outcome: ModerationOutcome::Approve,
            categories: Vec::new(),
            confidence: 1.0,
            reasons: Vec::new(),
            public_reason: None,
            urgent: false,
            evidence_hold: false,
            account_restriction: None,
        }
    }
}

/// An account restriction a human moderator may apply. The automated classifier never sets one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountRestriction {
    Warn,
    Suspend,
    Ban,
}

/// The public half of a moderation decision, shown to the author.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModerationNotice {
    pub outcome: ModerationOutcome,
    pub public_reason: String,
}

/// A person as other players see them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Author {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub trust: TrustLevel,
    pub role: Role,
}

impl Author {
    pub fn is_staff(&self) -> bool {
        self.role.is_staff()
    }
}

/// A full profile.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub created_at: i64,
    pub trust: TrustLevel,
    pub role: Role,
    pub status: AccountStatus,
    pub bio: String,
    pub avatar_seed: String,
    pub post_count: u32,
    /// Only set on the caller's own profile or for staff.
    pub restriction: Option<Restriction>,
}

/// A live restriction on an account.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Restriction {
    pub action: AccountRestriction,
    pub reason: String,
    pub expires_at: Option<i64>,
    pub created_at: i64,
}

/// A signed-in session. The token is returned once and kept by the launcher.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub user: Profile,
}

/// The server's public status. `moderation` is true only when this server's moderation engine
/// is enabled; the launcher must not call moderation operational without it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Health {
    pub ok: bool,
    pub version: String,
    pub moderation: bool,
    pub registrations: bool,
    pub time: i64,
    pub uptime_secs: u64,
}

/// A server advertisement attached to a post.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ServerListing {
    pub name: String,
    pub address: String,
    pub version: String,
    pub players: String,
    pub mods: String,
    pub region: String,
    pub whitelist: bool,
    pub description: String,
}

/// A looking-for-group post's details.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LfgListing {
    pub players: u8,
    pub version: String,
    pub mods: String,
    pub schedule: String,
    pub region: String,
    pub voice: bool,
    pub description: String,
}

/// An uploaded screenshot or creation. Images are re-encoded by the server before storage.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub state: ContentState,
    /// The path on the community server, resolved against the configured base URL.
    pub url: String,
}

/// A reaction count on a post or comment.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReactionSummary {
    pub like: u32,
    pub helpful: u32,
}

/// A reaction a player can give.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReactionKind {
    Like,
    Helpful,
}

impl ReactionKind {
    pub fn label(self) -> &'static str {
        match self {
            ReactionKind::Like => "Like",
            ReactionKind::Helpful => "Helpful",
        }
    }
}

/// A post as the feed and its page show it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PostView {
    pub id: String,
    pub author: Author,
    pub category: Category,
    pub title: String,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub state: ContentState,
    pub pinned: bool,
    pub locked: bool,
    pub score: u32,
    pub reactions: ReactionSummary,
    pub comment_count: u32,
    pub attachment: Option<Attachment>,
    pub server: Option<ServerListing>,
    pub lfg: Option<LfgListing>,
    pub my_reaction: Option<ReactionKind>,
    pub can_edit: bool,
    pub can_delete: bool,
    /// Set for the author and staff when the post is not published.
    pub moderation: Option<ModerationNotice>,
    /// Staff only: the automated verdict that put this in the queue.
    pub verdict: Option<Verdict>,
}

/// A comment as its post shows it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommentView {
    pub id: String,
    pub post_id: String,
    pub parent_id: Option<String>,
    pub author: Author,
    pub body: String,
    pub created_at: i64,
    pub state: ContentState,
    pub score: u32,
    pub reactions: ReactionSummary,
    pub my_reaction: Option<ReactionKind>,
    pub can_edit: bool,
    pub can_delete: bool,
    pub moderation: Option<ModerationNotice>,
}

/// One page of the feed.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FeedPage {
    pub posts: Vec<PostView>,
    pub next_cursor: Option<String>,
}

/// A notification for the signed-in player.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub kind: NotificationKind,
    pub text: String,
    pub post_id: Option<String>,
    pub created_at: i64,
    pub read: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    Reply,
    Reaction,
    Moderation,
    Appeal,
    Announcement,
}

/// A profile with its recent posts and the viewer's relationship to it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileView {
    pub profile: Profile,
    pub posts: Vec<PostView>,
    pub blocked: bool,
    pub muted: bool,
    pub can_block: bool,
    pub can_mute: bool,
    pub can_report: bool,
}

/// The categories a player can report under. The descriptions are shown in the report dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportReason {
    SexualContent,
    Harassment,
    HateSpeech,
    GroomingExploitation,
    Spam,
    Scam,
    PersonalInformation,
    Impersonation,
    Other,
}

impl ReportReason {
    pub const ALL: [ReportReason; 9] = [
        ReportReason::SexualContent,
        ReportReason::Harassment,
        ReportReason::HateSpeech,
        ReportReason::GroomingExploitation,
        ReportReason::Spam,
        ReportReason::Scam,
        ReportReason::PersonalInformation,
        ReportReason::Impersonation,
        ReportReason::Other,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            ReportReason::SexualContent => "sexual_content",
            ReportReason::Harassment => "harassment",
            ReportReason::HateSpeech => "hate_speech",
            ReportReason::GroomingExploitation => "grooming_exploitation",
            ReportReason::Spam => "spam",
            ReportReason::Scam => "scam",
            ReportReason::PersonalInformation => "personal_information",
            ReportReason::Impersonation => "impersonation",
            ReportReason::Other => "other",
        }
    }

    pub fn from_slug(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.slug() == value)
    }

    pub fn label(self) -> &'static str {
        match self {
            ReportReason::SexualContent => "Sexual or inappropriate content",
            ReportReason::Harassment => "Harassment or bullying",
            ReportReason::HateSpeech => "Hate speech or discrimination",
            ReportReason::GroomingExploitation => "Grooming or sexual exploitation concern",
            ReportReason::Spam => "Spam or a bot",
            ReportReason::Scam => "Scam or phishing",
            ReportReason::PersonalInformation => "Personal information",
            ReportReason::Impersonation => "Impersonation",
            ReportReason::Other => "Something else",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ReportReason::SexualContent => "Pornography or sexual content that does not belong here.",
            ReportReason::Harassment => "Targeted insults, bullying or intimidation.",
            ReportReason::HateSpeech => "Attacks on people because of who they are.",
            ReportReason::GroomingExploitation => {
                "An adult building trust with a minor, or sexual contact with a minor. Choose this for any concern about a child's safety."
            }
            ReportReason::Spam => "Repeated, automated or irrelevant posts.",
            ReportReason::Scam => "A fake giveaway, phishing link or attempt to steal an account.",
            ReportReason::PersonalInformation => "Someone's address, phone number or other private details.",
            ReportReason::Impersonation => "Someone pretending to be another player or Dusk staff.",
            ReportReason::Other => "A rule that is not listed here.",
        }
    }

    /// Reports about a child's safety go to the urgent queue and are never shown to ordinary
    /// moderators in more detail than the report itself.
    pub fn urgent(self) -> bool {
        self == ReportReason::GroomingExploitation
    }
}

/// What a report is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Post,
    Comment,
    Profile,
}

impl TargetKind {
    pub fn label(self) -> &'static str {
        match self {
            TargetKind::Post => "Post",
            TargetKind::Comment => "Comment",
            TargetKind::Profile => "Profile",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "post" => Some(TargetKind::Post),
            "comment" => Some(TargetKind::Comment),
            "profile" => Some(TargetKind::Profile),
            _ => None,
        }
    }
}

/// A report's state. The reporter sees `Received`, `Reviewing`, `Resolved` or `Dismissed`; the
/// confidential detail stays in the staff queue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    #[default]
    Received,
    Reviewing,
    Resolved,
    Dismissed,
    Escalated,
}

impl ReportStatus {
    pub fn label(self) -> &'static str {
        match self {
            ReportStatus::Received => "Received",
            ReportStatus::Reviewing => "Being reviewed",
            ReportStatus::Resolved => "Resolved",
            ReportStatus::Dismissed => "Reviewed, no action",
            ReportStatus::Escalated => "Escalated for safety review",
        }
    }
}

/// What a report's author is told when it closes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportAck {
    pub id: String,
    pub status: ReportStatus,
    pub message: String,
}

/// A report in the player's own list: status and a generic outcome, never staff notes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MyReport {
    pub id: String,
    pub target_kind: TargetKind,
    pub target_excerpt: String,
    pub reason: ReportReason,
    pub status: ReportStatus,
    pub created_at: i64,
    pub updated_at: i64,
    pub public_resolution: String,
}

/// A report in the staff queue, with the context a moderator needs to judge it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModReport {
    pub id: String,
    pub target_kind: TargetKind,
    pub target_id: String,
    pub target_excerpt: String,
    pub target_state: ContentState,
    pub target_author: Author,
    pub reporter: String,
    pub reason: ReportReason,
    pub details: String,
    pub created_at: i64,
    pub status: ReportStatus,
    pub urgent: bool,
    pub prior_actions: Vec<AuditEntry>,
    /// The reported content and, for a comment, the post around it. Never includes IPs.
    pub context: Vec<ReportContext>,
    pub assigned_to: Option<String>,
}

/// One piece of context in a report: the reported content and its surroundings.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportContext {
    pub label: String,
    pub author: String,
    pub body: String,
    pub created_at: i64,
    pub state: ContentState,
}

/// A pending post or comment in the moderation queue.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: String,
    pub kind: TargetKind,
    pub post_id: String,
    pub author: Author,
    pub created_at: i64,
    pub title: String,
    pub body: String,
    pub category: Option<Category>,
    pub state: ContentState,
    pub urgent: bool,
    pub verdict: Verdict,
    pub attachment: Option<Attachment>,
    pub prior_actions: Vec<AuditEntry>,
}

/// The dashboard's counts and recent activity.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModOverview {
    pub open_reports: u32,
    pub urgent_reports: u32,
    pub pending_posts: u32,
    pub pending_comments: u32,
    pub blocked_24h: u32,
    pub active_restrictions: u32,
    pub open_appeals: u32,
    pub live_connections: u32,
    pub oldest_pending_secs: u64,
    pub uptime_secs: u64,
    pub db_bytes: u64,
    pub recent: Vec<AuditEntry>,
    pub health: Health,
}

/// A user as the staff user search shows them: only what moderation needs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModUser {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub created_at: i64,
    pub trust: TrustLevel,
    pub role: Role,
    pub status: AccountStatus,
    pub restriction: Option<Restriction>,
    pub prior_actions: Vec<AuditEntry>,
    pub report_count: u32,
    pub post_count: u32,
}

/// Safety evidence held for an administrator. The snapshot itself is fetched separately with an
/// audit entry, never listed here.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvidenceEntry {
    pub id: String,
    pub target_kind: String,
    pub target_id: String,
    pub sha256: String,
    pub created_at: i64,
    pub legal_hold: bool,
    pub hold_reason: String,
}

/// A moderator action, recorded in the audit chain.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: String,
    pub actor: String,
    pub action: String,
    pub subject: String,
    pub reason: String,
    pub created_at: i64,
    /// Whether a later action reversed this one. The audit row itself is immutable.
    pub reversed: bool,
    /// The hash chain's head for this row, for the admin's verification view.
    pub hash: String,
    /// The moderation action this row recorded, when it recorded one. Staff reverse an action
    /// by this id; it is never the audit row's own id.
    #[serde(default)]
    pub action_id: Option<String>,
}

/// An appeal against a moderation action.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppealView {
    pub id: String,
    pub username: String,
    pub action: String,
    pub reason: String,
    pub body: String,
    pub status: AppealStatus,
    pub created_at: i64,
    pub original_moderator: String,
    pub decided_by: Option<String>,
    pub decision: Option<String>,
    pub decided_at: Option<i64>,
    /// True when the signed-in moderator may decide this appeal: not its original actor.
    pub can_decide: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppealStatus {
    #[default]
    Open,
    UnderReview,
    Upheld,
    Overturned,
    Withdrawn,
}

impl AppealStatus {
    pub fn label(self) -> &'static str {
        match self {
            AppealStatus::Open => "Open",
            AppealStatus::UnderReview => "Under review",
            AppealStatus::Upheld => "Upheld",
            AppealStatus::Overturned => "Overturned",
            AppealStatus::Withdrawn => "Withdrawn",
        }
    }
}

/// One of the signed-in player's own moderation actions, and whether it can be appealed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MyAction {
    pub id: String,
    pub action: String,
    pub reason: String,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub reversed: bool,
    pub appeal_status: Option<AppealStatus>,
    pub can_appeal: bool,
}

/// A live event. The server writes the same shape to its event log; the launcher's SSE reader
/// parses it back.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum LiveEvent {
    PostCreated(PostView),
    PostUpdated(PostView),
    PostDeleted { id: String },
    CommentCreated(CommentView),
    CommentUpdated(CommentView),
    CommentDeleted { post_id: String, id: String },
    ReactionUpdated { post_id: String, score: u32 },
    Notification(Notification),
    ModerationQueue,
    ReportUpdated { id: String, status: ReportStatus },
    AppealUpdated { id: String, status: AppealStatus },
    ServerNotice { message: String },
}

/// A post to create. `attachment_id` comes from a completed upload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PostDraft {
    pub category: Category,
    pub title: String,
    pub body: String,
    pub attachment_id: Option<String>,
    pub server: Option<ServerListing>,
    pub lfg: Option<LfgListing>,
}

/// A post edit. Only the author may edit, and every edit runs the checks again.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PostEdit {
    pub title: String,
    pub body: String,
}

/// A comment to create. `parent_id` makes a reply.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommentDraft {
    pub body: String,
    pub parent_id: Option<String>,
}

/// The result of toggling a reaction on a post or comment.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReactionResult {
    pub target_kind: TargetKind,
    pub target_id: String,
    pub reactions: ReactionSummary,
    pub my_reaction: Option<ReactionKind>,
    pub score: u32,
}

/// The viewer's block and mute relationship with another account.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Relation {
    pub blocked: bool,
    pub muted: bool,
}

/// The audit chain's verification result.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditVerification {
    pub ok: bool,
    pub rows: u32,
    pub message: String,
}

/// A report to file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportDraft {
    pub target_kind: TargetKind,
    pub target_id: String,
    pub reason: ReportReason,
    pub details: String,
}

/// A staff resolution of a report. `action` is one of `dismiss`, `remove`, `warn`, `suspend`,
/// `ban`, `escalate`, `approve`; the server validates it against the target and the actor.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResolveReport {
    pub action: String,
    pub reason: String,
    /// For a suspension: 1..=720 hours.
    pub hours: Option<u32>,
}

/// A staff action on a user, independent of a report.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserAction {
    /// Filled from the route's `{id}` by the server; clients may omit it.
    #[serde(default)]
    pub user_id: String,
    pub action: String,
    pub reason: String,
    pub hours: Option<u32>,
}

/// An appeal to file against one of the caller's actions.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppealDraft {
    pub action_id: String,
    pub body: String,
}

/// A moderator's appeal decision.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppealDecision {
    pub decision: String,
    pub explanation: String,
}

/// The feed's query, also used by the search box.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FeedQuery {
    pub category: Option<Category>,
    pub sort: Sort,
    pub q: String,
    pub cursor: Option<String>,
    pub limit: usize,
}

impl Default for FeedQuery {
    fn default() -> Self {
        FeedQuery {
            category: None,
            sort: Sort::Newest,
            q: String::new(),
            cursor: None,
            limit: PAGE,
        }
    }
}

/// The result of checking a username: the stored form.
pub fn normalize_username(input: &str) -> String {
    input.trim().to_ascii_lowercase()
}

/// A username's rules. Reserved names stop a new account from looking like staff.
pub fn validate_username(input: &str) -> Result<String, String> {
    let name = normalize_username(input);
    if !(3..=24).contains(&name.chars().count()) {
        return Err("Use 3 to 24 characters.".into());
    }
    let mut chars = name.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_lowercase()) {
        return Err("Start with a letter.".into());
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err("Use lowercase letters, numbers and underscores.".into());
    }
    const RESERVED: &[&str] = &[
        "admin",
        "administrator",
        "mod",
        "moderator",
        "dusk",
        "duskteam",
        "dusk_team",
        "staff",
        "support",
        "system",
        "official",
        "community",
        "launcher",
        "playdusk",
    ];
    if RESERVED.contains(&name.as_str()) {
        return Err("That name is reserved for Dusk staff.".into());
    }
    Ok(name)
}

/// A display name's rules. Staff claims are refused for ordinary accounts.
pub fn validate_display_name(input: &str, staff: bool) -> Result<String, String> {
    let name = input.trim();
    if !(2..=MAX_DISPLAY).contains(&name.chars().count()) {
        return Err("Use 2 to 32 characters.".into());
    }
    if name.chars().any(|c| c.is_control() || is_invisible(c)) {
        return Err("Use visible characters only.".into());
    }
    if name.contains("://") || name.contains('@') {
        return Err("A display name cannot be a link or an address.".into());
    }
    let lower = name.to_lowercase();
    if !staff
        && [
            "dusk team",
            "dusk staff",
            "duskteam",
            "moderator",
            "administrator",
            "admin",
            "official dusk",
        ]
        .iter()
        .any(|claim| lower.contains(claim))
    {
        return Err("That name claims to be Dusk staff.".into());
    }
    Ok(name.to_string())
}

/// A password's rules. Length is the important part; a short list of the most common passwords
/// stops the worst choices without pretending to be a strength meter.
pub fn validate_password(input: &str) -> Result<(), String> {
    if input.chars().count() < MIN_PASSWORD {
        return Err(format!("Use at least {MIN_PASSWORD} characters."));
    }
    if input.chars().count() > MAX_PASSWORD {
        return Err(format!("Use at most {MAX_PASSWORD} characters."));
    }
    if input.trim().is_empty() || input.chars().all(|c| c.is_whitespace()) {
        return Err("Use a password with visible characters.".into());
    }
    let lower = input.to_lowercase();
    const COMMON: &[&str] = &[
        "password",
        "password1",
        "password123",
        "1234567890",
        "123456789",
        "qwertyuiop",
        "qwerty123",
        "letmein123",
        "iloveyou",
        "minecraft",
        "minecraft123",
        "dusklauncher",
        "changeme",
        "admin12345",
    ];
    if COMMON.contains(&lower.as_str()) {
        return Err("That password is too common.".into());
    }
    Ok(())
}

/// Whether a character is a direction override or zero-width character that could hide text.
pub fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{feff}'
    )
}

/// Cleans one piece of player text: CRLF to LF, invisible characters removed, control
/// characters refused, ends trimmed.
pub fn clean_text(input: &str) -> Result<String, String> {
    let mut out = String::with_capacity(input.len());
    let mut last_was_space = false;
    for c in input.replace("\r\n", "\n").replace('\r', "\n").chars() {
        if is_invisible(c) {
            continue;
        }
        if c == '\n' {
            out.push('\n');
            last_was_space = false;
            continue;
        }
        if c == '\t' {
            out.push(' ');
            continue;
        }
        if c.is_control() {
            return Err("Use ordinary text only.".into());
        }
        if c == ' ' {
            if last_was_space {
                continue;
            }
            last_was_space = true;
        } else {
            last_was_space = false;
        }
        out.push(c);
    }
    Ok(out.trim().to_string())
}

/// A title or body, checked for length and content.
pub fn validate_post_text(title: &str, body: &str) -> Result<(String, String), String> {
    let title = clean_text(title)?;
    let body = clean_text(body)?;
    if title.chars().count() < 3 {
        return Err("Give the post a title of at least 3 characters.".into());
    }
    if title.chars().count() > MAX_TITLE {
        return Err(format!("Keep the title under {MAX_TITLE} characters."));
    }
    if body.is_empty() {
        return Err("Write something in the post.".into());
    }
    if body.chars().count() > MAX_BODY {
        return Err(format!("Keep the post under {MAX_BODY} characters."));
    }
    Ok((title, body))
}

/// A comment's body.
pub fn validate_comment(body: &str) -> Result<String, String> {
    let body = clean_text(body)?;
    if body.is_empty() {
        return Err("Write a comment first.".into());
    }
    if body.chars().count() > MAX_COMMENT {
        return Err(format!("Keep the comment under {MAX_COMMENT} characters."));
    }
    Ok(body)
}

/// A report's optional explanation.
pub fn validate_details(details: &str) -> Result<String, String> {
    let details = clean_text(details)?;
    if details.chars().count() > MAX_DETAILS {
        return Err(format!("Keep this under {MAX_DETAILS} characters."));
    }
    Ok(details)
}

/// A bio.
pub fn validate_bio(bio: &str) -> Result<String, String> {
    let bio = clean_text(bio)?;
    if bio.chars().count() > MAX_BIO {
        return Err(format!("Keep the bio under {MAX_BIO} characters."));
    }
    Ok(bio)
}

/// One line of text, cut to `max` characters at a character boundary.
pub fn excerpt(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(if c == '\n' { ' ' } else { c });
    }
    out
}

/// The server's version, shared with the health endpoint and the launcher's About card.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_are_normalised_and_reserved_names_refused() {
        assert_eq!(validate_username("  Alice_1 ").unwrap(), "alice_1");
        for bad in ["ab", "1alice", "alice!", "admin", "dusk_team", "a".repeat(25).as_str()] {
            assert!(validate_username(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn display_names_refuse_staff_claims_and_links() {
        assert!(validate_display_name("Alice", false).is_ok());
        assert!(validate_display_name("Dusk Team", false).is_err());
        assert!(validate_display_name("Moderator Alice", false).is_err());
        assert!(validate_display_name("Dusk Team", true).is_ok());
        assert!(validate_display_name("https://example.com", false).is_err());
        assert!(validate_display_name("a\u{202e}b", false).is_err());
    }

    #[test]
    fn text_is_cleaned_and_limited() {
        assert_eq!(clean_text("  a\r\nb\tc  ").unwrap(), "a\nb c");
        assert!(clean_text("a\u{0000}b").is_err());
        assert!(validate_post_text("Hi", "body").is_err());
        assert!(validate_post_text("Hello", "body").is_ok());
        assert!(validate_comment("  ").is_err());
        assert_eq!(excerpt("one\ntwo", 20), "one two");
    }

    #[test]
    fn passwords_need_length_and_are_not_common() {
        assert!(validate_password("short").is_err());
        assert!(validate_password("password123").is_err());
        assert!(validate_password("correct horse battery staple").is_ok());
    }
}
