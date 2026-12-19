//! Posts, comments, reactions, profiles, blocks, reports and the feed. Every operation checks
//! the caller's role and account status against the database; nothing here trusts a client.

use super::*;
use crate::moderation::{classify, ModerationInput};
use crate::model::{
    excerpt, validate_bio, validate_comment, validate_details, validate_display_name,
    validate_post_text, ModerationNotice, ReactionResult, Relation, Sort, TargetKind,
};
use rusqlite::types::Value as SqlValue;
use rusqlite::Row;

/// Every post column [`post_view_from_row`] reads. `?1` is always the viewer's id (or "").
const POST_SELECT: &str = "
SELECT p.id, p.category, p.title, p.body, p.state, p.created_at, p.updated_at,
       p.pinned, p.locked, p.score, p.reaction_like, p.reaction_helpful, p.comment_count,
       p.attachment_id, up.state, up.width, up.height,
       p.server_json, p.lfg_json, p.verdict_json, p.outcome, p.public_reason,
       p.urgent, p.evidence_hold,
       u.id, u.username, u.display_name, u.trust, u.role,
       (SELECT kind FROM reactions r WHERE r.target_kind = 'post' AND r.target_id = p.id AND r.user_id = ?1)
FROM posts p
JOIN users u ON u.id = p.author_id
LEFT JOIN uploads up ON up.id = p.attachment_id
";

const COMMENT_SELECT: &str = "
SELECT c.id, c.post_id, c.parent_id, c.body, c.state, c.created_at, c.score,
       c.reaction_like, c.reaction_helpful, c.verdict_json, c.outcome, c.public_reason,
       c.urgent, c.evidence_hold,
       u.id, u.username, u.display_name, u.trust, u.role,
       (SELECT kind FROM reactions r WHERE r.target_kind = 'comment' AND r.target_id = c.id AND r.user_id = ?1)
FROM comments c
JOIN users u ON u.id = c.author_id
";

fn viewer_id(viewer: Option<&User>) -> &str {
    viewer.map_or("", |u| u.id.as_str())
}

fn is_staff(viewer: Option<&User>) -> bool {
    viewer.is_some_and(|u| u.role.is_staff())
}

fn author_from_row(r: &Row<'_>, offset: usize) -> rusqlite::Result<Author> {
    Ok(Author {
        id: r.get(offset)?,
        username: r.get(offset + 1)?,
        display_name: r.get(offset + 2)?,
        trust: trust_from_db(&r.get::<_, String>(offset + 3)?),
        role: role_from_db(&r.get::<_, String>(offset + 4)?),
    })
}

fn post_view_from_row(r: &Row<'_>, viewer: Option<&User>) -> rusqlite::Result<PostView> {
    let id: String = r.get(0)?;
    let category = Category::from_slug(&r.get::<_, String>(1)?).unwrap_or(Category::Discussions);
    let state = state_from_db(&r.get::<_, String>(4)?);
    let author = author_from_row(r, 24)?;
    let attachment_id: Option<String> = r.get(13)?;
    let up_state: Option<String> = r.get(14)?;
    let attachment = match (attachment_id, up_state) {
        (Some(aid), Some(state)) => Some(Attachment {
            url: format!("/v1/attachments/{aid}"),
            id: aid,
            width: r.get::<_, Option<i64>>(15)?.unwrap_or(0) as u32,
            height: r.get::<_, Option<i64>>(16)?.unwrap_or(0) as u32,
            state: state_from_db(&state),
        }),
        _ => None,
    };
    let server = r
        .get::<_, Option<String>>(17)?
        .and_then(|s| serde_json::from_str(&s).ok());
    let lfg = r
        .get::<_, Option<String>>(18)?
        .and_then(|s| serde_json::from_str(&s).ok());
    let verdict: Option<Verdict> = r
        .get::<_, String>(19)?
        .parse::<serde_json::Value>()
        .ok()
        .and_then(|v| serde_json::from_value(v).ok());
    let outcome = outcome_from_db(&r.get::<_, String>(20)?);
    let public_reason: Option<String> = r.get(21)?;
    let is_author = viewer.is_some_and(|v| v.id == author.id);
    let staff = is_staff(viewer);
    let my_reaction: Option<String> = r.get(29)?;
    let my_reaction = my_reaction.map(|k| react_kind_from_db(&k));
    let editable = matches!(
        state,
        ContentState::Published | ContentState::Pending | ContentState::Blocked
    );
    let moderation = if state != ContentState::Published && (is_author || staff) {
        Some(ModerationNotice {
            outcome,
            public_reason: public_reason
                .clone()
                .unwrap_or_else(|| "This post is not published.".to_string()),
        })
    } else {
        None
    };
    Ok(PostView {
        id,
        author,
        category,
        title: r.get(2)?,
        body: r.get(3)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
        state,
        pinned: r.get::<_, i64>(7)? != 0,
        locked: r.get::<_, i64>(8)? != 0,
        score: r.get::<_, i64>(9)? as u32,
        reactions: ReactionSummary {
            like: r.get::<_, i64>(10)? as u32,
            helpful: r.get::<_, i64>(11)? as u32,
        },
        comment_count: r.get::<_, i64>(12)? as u32,
        attachment,
        server,
        lfg,
        my_reaction,
        can_edit: is_author && editable,
        can_delete: (is_author || staff) && editable,
        moderation,
        verdict: if staff { verdict } else { None },
    })
}

fn comment_view_from_row(r: &Row<'_>, viewer: Option<&User>) -> rusqlite::Result<CommentView> {
    let id: String = r.get(0)?;
    let state = state_from_db(&r.get::<_, String>(4)?);
    let author = author_from_row(r, 14)?;
    let is_author = viewer.is_some_and(|v| v.id == author.id);
    let staff = is_staff(viewer);
    let outcome = outcome_from_db(&r.get::<_, String>(10)?);
    let public_reason: Option<String> = r.get(11)?;
    let my_reaction: Option<String> = r.get(19)?;
    let editable = matches!(
        state,
        ContentState::Published | ContentState::Pending | ContentState::Blocked
    );
    let moderation = if state != ContentState::Published && (is_author || staff) {
        Some(ModerationNotice {
            outcome,
            public_reason: public_reason
                .clone()
                .unwrap_or_else(|| "This comment is not published.".to_string()),
        })
    } else {
        None
    };
    Ok(CommentView {
        id,
        post_id: r.get(1)?,
        parent_id: r.get(2)?,
        author,
        body: r.get(3)?,
        created_at: r.get(5)?,
        state,
        score: r.get::<_, i64>(6)? as u32,
        reactions: ReactionSummary {
            like: r.get::<_, i64>(7)? as u32,
            helpful: r.get::<_, i64>(8)? as u32,
        },
        my_reaction: my_reaction.map(|k| react_kind_from_db(&k)),
        can_edit: is_author && editable,
        can_delete: (is_author || staff) && editable,
        moderation,
    })
}

pub(crate) fn load_post(conn: &Connection, viewer: Option<&User>, id: &str) -> StoreResult<Option<PostView>> {
    let mut stmt = conn.prepare(&format!("{POST_SELECT} WHERE p.id = ?2"))?;
    let mut rows = stmt.query(rusqlite::params![viewer_id(viewer), id])?;
    if let Some(row) = rows.next()? {
        Ok(Some(post_view_from_row(row, viewer)?))
    } else {
        Ok(None)
    }
}

pub(crate) fn load_comment(conn: &Connection, viewer: Option<&User>, id: &str) -> StoreResult<Option<CommentView>> {
    let mut stmt = conn.prepare(&format!("{COMMENT_SELECT} WHERE c.id = ?2"))?;
    let mut rows = stmt.query(rusqlite::params![viewer_id(viewer), id])?;
    if let Some(row) = rows.next()? {
        Ok(Some(comment_view_from_row(row, viewer)?))
    } else {
        Ok(None)
    }
}

/// Whether a viewer may see an unpublished post: its author and staff only.
fn can_see_post(viewer: Option<&User>, author_id: &str, state: ContentState) -> bool {
    match state {
        ContentState::Published => true,
        ContentState::Deleted => is_staff(viewer),
        _ => viewer.is_some_and(|v| v.id == author_id || v.role.is_staff()),
    }
}

/// Whether two accounts have blocked each other in either direction.
pub(crate) fn blocked_between(conn: &Connection, a: &str, b: &str) -> StoreResult<bool> {
    if a.is_empty() || b.is_empty() || a == b {
        return Ok(false);
    }
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM blocks WHERE (blocker_id = ?1 AND blocked_id = ?2) OR (blocker_id = ?2 AND blocked_id = ?1)",
        rusqlite::params![a, b],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Whether `viewer` has muted `author`.
fn muted_by(conn: &Connection, viewer_id: &str, author_id: &str) -> StoreResult<bool> {
    if viewer_id.is_empty() {
        return Ok(false);
    }
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM mutes WHERE user_id = ?1 AND muted_id = ?2",
        rusqlite::params![viewer_id, author_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// True when text contains something that looks like a link. Used only for the new-account
/// hold: a new account's links wait for a moderator even when the classifier approves them.
pub(crate) fn contains_link(text: &str) -> bool {
    text.split_whitespace().any(|token| {
        let t = token.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\''));
        let lower = t.to_lowercase();
        lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("www.")
            || lower.contains("://")
    })
}

/// Applies the trust-level hold: a New account's text with links waits for a moderator even when
/// the automated classifier approved it. Trust never skips a check, it only adds this hold.
pub(crate) fn apply_trust_hold(verdict: &mut Verdict, user: &User, text: &str) {
    if verdict.outcome == ModerationOutcome::Approve
        && user.trust == TrustLevel::New
        && contains_link(text)
    {
        verdict.outcome = ModerationOutcome::Review;
        verdict.confidence = verdict.confidence.min(0.9);
        verdict
            .reasons
            .push("new account: links are checked before they appear".to_string());
        verdict.public_reason =
            Some("New accounts' links are checked by a moderator before they appear.".to_string());
    }
}

/// Stores a hashed snapshot of the post or comment for the safety evidence hold. Only
/// administrators can read it back, and reading it writes an audit entry.
pub(crate) fn hold_evidence(
    conn: &Connection,
    target_kind: &str,
    target_id: &str,
    snapshot: serde_json::Value,
    reason: &str,
    created_by: &str,
) -> StoreResult<()> {
    let already: i64 = conn.query_row(
        "SELECT COUNT(*) FROM safety_evidence WHERE target_kind = ?1 AND target_id = ?2 AND hold_reason = ?3",
        rusqlite::params![target_kind, target_id, reason],
        |r| r.get(0),
    )?;
    if already > 0 {
        return Ok(());
    }
    record_evidence(conn, target_kind, target_id, &snapshot, reason, Some(created_by))?;
    Ok(())
}

/// Validates a server listing and returns its cleaned form plus the text the classifier sees.
fn validate_server_listing(listing: &ServerListing) -> StoreResult<(ServerListing, String)> {
    let clean = |value: &str, max: usize, label: &str| -> StoreResult<String> {
        let text = clean_text(value).map_err(StoreError::Invalid)?;
        if text.chars().count() > max {
            return Err(StoreError::Invalid(format!(
                "Keep the server {label} under {max} characters."
            )));
        }
        Ok(text)
    };
    let name = clean(&listing.name, 48, "name")?;
    let address = clean(&listing.address, 80, "address")?;
    let version = clean(&listing.version, 24, "version")?;
    let players = clean(&listing.players, 24, "player count")?;
    let mods = clean(&listing.mods, 80, "mod list")?;
    let region = clean(&listing.region, 32, "region")?;
    let description = clean(&listing.description, 400, "description")?;
    if name.chars().count() < 2 {
        return Err(StoreError::Invalid("Give the server a name.".into()));
    }
    if address.chars().count() < 3 || address.contains(char::is_whitespace) {
        return Err(StoreError::Invalid(
            "Enter the server address as host or host:port.".into(),
        ));
    }
    let text = format!("{name} {address} {version} {players} {mods} {region} {description}");
    Ok((
        ServerListing {
            name,
            address,
            version,
            players,
            mods,
            region,
            whitelist: listing.whitelist,
            description,
        },
        text,
    ))
}

/// Validates a looking-for-group listing.
fn validate_lfg_listing(listing: &LfgListing) -> StoreResult<(LfgListing, String)> {
    let clean = |value: &str, max: usize, label: &str| -> StoreResult<String> {
        let text = clean_text(value).map_err(StoreError::Invalid)?;
        if text.chars().count() > max {
            return Err(StoreError::Invalid(format!(
                "Keep the LFG {label} under {max} characters."
            )));
        }
        Ok(text)
    };
    let version = clean(&listing.version, 24, "version")?;
    let mods = clean(&listing.mods, 80, "mod list")?;
    let schedule = clean(&listing.schedule, 48, "schedule")?;
    let region = clean(&listing.region, 32, "region")?;
    let description = clean(&listing.description, 300, "description")?;
    if listing.players == 0 || listing.players > 100 {
        return Err(StoreError::Invalid(
            "Enter how many players you are looking for (1 to 100).".into(),
        ));
    }
    let text = format!("{version} {mods} {schedule} {region} {description}");
    Ok((
        LfgListing {
            players: listing.players,
            version,
            mods,
            schedule,
            region,
            voice: listing.voice,
            description,
        },
        text,
    ))
}

impl Store {
    // ---- feed -------------------------------------------------------------------------------

    /// One page of the published feed. Posts from accounts the viewer blocked (or that blocked
    /// the viewer) are left out, as are unpublished posts.
    pub fn feed(&self, viewer: Option<&User>, query: &FeedQuery) -> StoreResult<FeedPage> {
        let limit = query.limit.clamp(1, 50);
        let q = clean_text(&query.q).unwrap_or_default();
        let q = q.chars().take(80).collect::<String>();
        let conn = self.conn();
        let mut sql = format!("{POST_SELECT} WHERE p.state = 'published'");
        let mut args: Vec<SqlValue> = vec![SqlValue::Text(viewer_id(viewer).to_string())];
        if let Some(category) = query.category {
            sql.push_str(" AND p.category = ?");
            args.push(SqlValue::Text(category.slug().to_string()));
        }
        let vid = viewer_id(viewer);
        if !vid.is_empty() {
            sql.push_str(
                " AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = ? AND b.blocked_id = p.author_id) OR (b.blocker_id = p.author_id AND b.blocked_id = ?))",
            );
            args.push(SqlValue::Text(vid.to_string()));
            args.push(SqlValue::Text(vid.to_string()));
        }
        if !q.is_empty() {
            let pattern = format!("%{}%", escape_like(&q));
            sql.push_str(" AND (p.title LIKE ? ESCAPE '\\' OR p.body LIKE ? ESCAPE '\\')");
            args.push(SqlValue::Text(pattern.clone()));
            args.push(SqlValue::Text(pattern));
        }
        match query.sort {
            Sort::Newest => {
                if let Some((nums, id)) = query.cursor.as_deref().and_then(|c| parse_cursor_parts(c, 1)) {
                    let created_at = nums[0];
                    sql.push_str(" AND (p.created_at < ? OR (p.created_at = ? AND p.id < ?))");
                    args.push(SqlValue::Integer(created_at));
                    args.push(SqlValue::Integer(created_at));
                    args.push(SqlValue::Text(id));
                }
                sql.push_str(" ORDER BY p.created_at DESC, p.id DESC LIMIT ?");
            }
            Sort::Popular => {
                if let Some((nums, id)) = query.cursor.as_deref().and_then(|c| parse_cursor_parts(c, 2)) {
                    let (score, created_at) = (nums[0], nums[1]);
                    sql.push_str(
                        " AND (p.score < ? OR (p.score = ? AND (p.created_at < ? OR (p.created_at = ? AND p.id < ?))))",
                    );
                    args.push(SqlValue::Integer(score));
                    args.push(SqlValue::Integer(score));
                    args.push(SqlValue::Integer(created_at));
                    args.push(SqlValue::Integer(created_at));
                    args.push(SqlValue::Text(id));
                }
                sql.push_str(" ORDER BY p.score DESC, p.created_at DESC, p.id DESC LIMIT ?");
            }
        }
        args.push(SqlValue::Integer((limit + 1) as i64));
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |row| {
            post_view_from_row(row, viewer)
        })?;
        let mut posts = Vec::new();
        for row in rows {
            posts.push(row?);
        }
        let has_more = posts.len() > limit;
        posts.truncate(limit);
        let next_cursor = if has_more {
            posts.last().map(|p| match query.sort {
                Sort::Newest => format!("{}:{}", p.created_at, p.id),
                Sort::Popular => format!("{}:{}:{}", p.score, p.created_at, p.id),
            })
        } else {
            None
        };
        Ok(FeedPage { posts, next_cursor })
    }

    /// One post. Unpublished posts are only returned to their author and staff.
    pub fn get_post(&self, viewer: Option<&User>, id: &str) -> StoreResult<PostView> {
        let conn = self.conn();
        let post = load_post(&conn, viewer, id)?
            .ok_or_else(|| StoreError::NotFound("That post does not exist.".into()))?;
        let author_id: String = conn.query_row(
            "SELECT author_id FROM posts WHERE id = ?1",
            rusqlite::params![id],
            |r| r.get(0),
        )?;
        if !can_see_post(viewer, &author_id, post.state) {
            return Err(StoreError::NotFound("That post does not exist.".into()));
        }
        if let Some(v) = viewer {
            if blocked_between(&conn, &v.id, &author_id)? {
                return Err(StoreError::NotFound("That post does not exist.".into()));
            }
        }
        Ok(post)
    }

    /// Creates a post. Validation and automated moderation run before the row is written.
    pub fn create_post(&self, user: &User, draft: PostDraft) -> StoreResult<PostView> {
        require_active(user)?;
        if draft.category == Category::Announcements && !user.role.is_staff() {
            return Err(StoreError::Forbidden(
                "Official announcements can only be posted by Dusk staff.".into(),
            ));
        }
        let (title, body) = validate_post_text(&draft.title, &draft.body).map_err(StoreError::Invalid)?;
        let (server, lfg, listing_text) = match draft.category {
            Category::Servers => {
                let listing = draft.server.as_ref().ok_or_else(|| {
                    StoreError::Invalid("Add the server details to your listing.".into())
                })?;
                let (server, text) = validate_server_listing(listing)?;
                (Some(server), None, text)
            }
            Category::LookingForGroup => {
                let listing = draft.lfg.as_ref().ok_or_else(|| {
                    StoreError::Invalid("Add the looking-for-group details to your post.".into())
                })?;
                let (lfg, text) = validate_lfg_listing(listing)?;
                (None, Some(lfg), text)
            }
            _ => (None, None, String::new()),
        };
        let conn = self.conn();
        // The attachment, if any, must belong to this account and be unused.
        let attachment: Option<(String, String, String, u32, u32)> = match draft.attachment_id.as_deref() {
            Some(aid) => {
                let row: Option<(String, String, String, i64, i64)> = conn
                    .query_row(
                        "SELECT owner_id, sha256, state, width, height FROM uploads WHERE id = ?1",
                        rusqlite::params![aid],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()?;
                let Some((owner, sha, state, w, h)) = row else {
                    return Err(StoreError::Invalid("That image upload was not found.".into()));
                };
                if owner != user.id {
                    return Err(StoreError::Forbidden(
                        "You can only attach your own uploads.".into(),
                    ));
                }
                if state != "pending" && state != "approved" {
                    return Err(StoreError::Invalid(
                        "That image cannot be used in a post.".into(),
                    ));
                }
                let used: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM posts WHERE attachment_id = ?1",
                    rusqlite::params![aid],
                    |r| r.get(0),
                )?;
                if used > 0 {
                    return Err(StoreError::Conflict(
                        "That image is already attached to another post.".into(),
                    ));
                }
                Some((aid.to_string(), sha, state, w as u32, h as u32))
            }
            None => None,
        };
        let has_image = attachment.is_some();
        let image_hashes: Vec<String> = attachment
            .as_ref()
            .map(|a| vec![a.1.clone()])
            .unwrap_or_default();
        let moderation_text = if listing_text.is_empty() {
            body.clone()
        } else {
            format!("{body}\n{listing_text}")
        };
        let mut verdict = classify(&ModerationInput {
            title: &title,
            body: &moderation_text,
            category: Some(draft.category),
            author_name: &user.username,
            author_role: user.role,
            has_image,
            image_hashes: &image_hashes,
            blocked_hashes: &self.blocked_hashes,
        });
        apply_trust_hold(&mut verdict, user, &moderation_text);
        let state = verdict.state();
        let id = new_id();
        let now = now_ms();
        let verdict_json = serde_json::to_string(&verdict).map_err(|e| StoreError::Internal(e.to_string()))?;
        let server_json = server
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| StoreError::Internal(e.to_string()))?;
        let lfg_json = lfg
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| StoreError::Internal(e.to_string()))?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO posts (id, author_id, category, title, body, state, created_at, updated_at,
                score, attachment_id, server_json, lfg_json, verdict_json, outcome, public_reason,
                urgent, evidence_hold)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, 0, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            rusqlite::params![
                id,
                user.id,
                draft.category.slug(),
                title,
                body,
                state_to_db(state),
                now,
                draft.attachment_id,
                server_json,
                lfg_json,
                verdict_json,
                outcome_to_db(verdict.outcome),
                verdict.public_reason,
                i64::from(verdict.urgent),
                i64::from(verdict.evidence_hold),
            ],
        )?;
        if state == ContentState::Published {
            if let Some(aid) = &draft.attachment_id {
                tx.execute(
                    "UPDATE uploads SET state = 'approved', reviewed_at = ?1 WHERE id = ?2",
                    rusqlite::params![now, aid],
                )?;
            }
        }
        if verdict.evidence_hold {
            let snapshot = serde_json::json!({
                "kind": "post",
                "id": id,
                "author": user.username,
                "author_id": user.id,
                "title": title,
                "body": moderation_text,
                "category": draft.category.slug(),
                "created_at": now,
                "attachment_sha256": image_hashes.first(),
                "reasons": verdict.reasons.clone(),
            });
            let reason = verdict.reasons.first().cloned().unwrap_or_else(|| "safety escalation".into());
            hold_evidence(&tx, "post", &id, snapshot, &reason, "automated")?;
        }
        if state == ContentState::Published {
            let public = load_post(&tx, None, &id)?
                .ok_or_else(|| StoreError::Internal("created post missing".into()))?;
            Store::enqueue_event(&tx, "public", &LiveEvent::PostCreated(public))?;
            if draft.category == Category::Announcements {
                announce(&tx, &id, &title, &user.id)?;
            }
        } else {
            append_audit(
                &tx,
                "automated",
                "Automated moderation",
                auto_action(verdict.outcome),
                &format!("post:{id}"),
                verdict.reasons.first().map(String::as_str).unwrap_or("held for review"),
                None,
            )?;
            let notice = verdict
                .public_reason
                .clone()
                .unwrap_or_else(|| "This post is being checked by a moderator.".into());
            notify(&tx, &user.id, NotificationKind::Moderation, notice, Some(&id))?;
            Store::enqueue_event(&tx, "staff", &LiveEvent::ModerationQueue)?;
        }
        let view = load_post(&tx, Some(user), &id)?
            .ok_or_else(|| StoreError::Internal("created post missing".into()))?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(view)
    }

    /// Edits a post. Only its author may edit, and every edit runs validation and moderation
    /// again; an edited post can return to review, be blocked, or be published fresh.
    pub fn edit_post(&self, user: &User, id: &str, edit: PostEdit) -> StoreResult<PostView> {
        require_active(user)?;
        let (title, body) = validate_post_text(&edit.title, &edit.body).map_err(StoreError::Invalid)?;
        let conn = self.conn();
        let row: Option<(String, String, String, Option<String>, Option<String>, Option<String>, String, i64, i64)> = conn
            .query_row(
                "SELECT author_id, category, state, server_json, lfg_json, attachment_id, verdict_json, urgent, evidence_hold FROM posts WHERE id = ?1",
                rusqlite::params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)),
            )
            .optional()?;
        let Some((author_id, category_slug, state_db, server_json, lfg_json, attachment_id, _, _, _)) = row else {
            return Err(StoreError::NotFound("That post does not exist.".into()));
        };
        if author_id != user.id {
            return Err(StoreError::Forbidden("You can only edit your own posts.".into()));
        }
        let state = state_from_db(&state_db);
        if !matches!(state, ContentState::Published | ContentState::Pending | ContentState::Blocked) {
            return Err(StoreError::Conflict("This post can no longer be edited.".into()));
        }
        let category = Category::from_slug(&category_slug).unwrap_or(Category::Discussions);
        let mut listing_text = String::new();
        if let Some(text) = &server_json {
            if let Ok(listing) = serde_json::from_str::<ServerListing>(text) {
                listing_text = format!(
                    "{} {} {} {} {} {} {}",
                    listing.name, listing.address, listing.version, listing.players, listing.mods, listing.region, listing.description
                );
            }
        } else if let Some(text) = &lfg_json {
            if let Ok(listing) = serde_json::from_str::<LfgListing>(text) {
                listing_text = format!(
                    "{} {} {} {} {}",
                    listing.version, listing.mods, listing.schedule, listing.region, listing.description
                );
            }
        }
        let attachment_sha: Option<String> = match &attachment_id {
            Some(aid) => conn
                .query_row(
                    "SELECT sha256 FROM uploads WHERE id = ?1",
                    rusqlite::params![aid],
                    |r| r.get(0),
                )
                .optional()?,
            None => None,
        };
        let image_hashes: Vec<String> = attachment_sha.clone().into_iter().collect();
        let moderation_text = if listing_text.is_empty() {
            body.clone()
        } else {
            format!("{body}\n{listing_text}")
        };
        let mut verdict = classify(&ModerationInput {
            title: &title,
            body: &moderation_text,
            category: Some(category),
            author_name: &user.username,
            author_role: user.role,
            has_image: attachment_sha.is_some(),
            image_hashes: &image_hashes,
            blocked_hashes: &self.blocked_hashes,
        });
        apply_trust_hold(&mut verdict, user, &moderation_text);
        let new_state = verdict.state();
        let now = now_ms();
        let verdict_json = serde_json::to_string(&verdict).map_err(|e| StoreError::Internal(e.to_string()))?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE posts SET title = ?1, body = ?2, state = ?3, verdict_json = ?4, outcome = ?5,
                    public_reason = ?6, urgent = ?7, evidence_hold = ?8, updated_at = ?9, edited_at = ?9
             WHERE id = ?10",
            rusqlite::params![
                title,
                body,
                state_to_db(new_state),
                verdict_json,
                outcome_to_db(verdict.outcome),
                verdict.public_reason,
                i64::from(verdict.urgent),
                i64::from(verdict.evidence_hold),
                now,
                id
            ],
        )?;
        if verdict.evidence_hold {
            let snapshot = serde_json::json!({
                "kind": "post",
                "id": id,
                "author": user.username,
                "title": title,
                "body": moderation_text,
                "created_at": now,
                "edited": true,
                "reasons": verdict.reasons.clone(),
            });
            let reason = verdict.reasons.first().cloned().unwrap_or_else(|| "safety escalation".into());
            let already_held: i64 = tx.query_row(
                "SELECT COUNT(*) FROM safety_evidence WHERE target_kind = 'post' AND target_id = ?1 AND hold_reason = ?2",
                rusqlite::params![id, reason],
                |r| r.get(0),
            )?;
            if already_held == 0 {
                hold_evidence(&tx, "post", id, snapshot, &format!("edit: {reason}"), "automated")?;
            }
        }
        if new_state == ContentState::Published {
            let public = load_post(&tx, None, id)?
                .ok_or_else(|| StoreError::Internal("post missing".into()))?;
            Store::enqueue_event(&tx, "public", &LiveEvent::PostUpdated(public))?;
            if state == ContentState::Published {
                // Existing readers already have the post; nothing else to do.
            }
        } else {
            if state == ContentState::Published {
                Store::enqueue_event(&tx, "public", &LiveEvent::PostDeleted { id: id.to_string() })?;
            }
            append_audit(
                &tx,
                "automated",
                "Automated moderation",
                auto_action(verdict.outcome),
                &format!("post:{id}"),
                "edited post held by automated moderation",
                None,
            )?;
            let notice = verdict
                .public_reason
                .clone()
                .unwrap_or_else(|| "This post is being checked by a moderator.".into());
            notify(&tx, &user.id, NotificationKind::Moderation, notice, Some(id))?;
            Store::enqueue_event(&tx, "staff", &LiveEvent::ModerationQueue)?;
        }
        let view = load_post(&tx, Some(user), id)?
            .ok_or_else(|| StoreError::Internal("post missing".into()))?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(view)
    }

    /// Deletes a post. Its author deletes it outright; a staff member's removal is recorded as
    /// a moderation action and audited. Deleted posts leave the public feed at once.
    pub fn delete_post(&self, user: &User, id: &str) -> StoreResult<()> {
        let conn = self.conn();
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT author_id, state FROM posts WHERE id = ?1",
                rusqlite::params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((author_id, state_db)) = row else {
            return Err(StoreError::NotFound("That post does not exist.".into()));
        };
        let state = state_from_db(&state_db);
        if !matches!(state, ContentState::Published | ContentState::Pending | ContentState::Blocked) {
            return Err(StoreError::NotFound("That post does not exist.".into()));
        }
        let is_author = author_id == user.id;
        let staff = user.role.is_staff();
        if !is_author && !staff {
            return Err(StoreError::Forbidden("You can only delete your own posts.".into()));
        }
        if !is_author {
            staff_may_act_on(&conn, user, &author_id)?;
        }
        let now = now_ms();
        let tx = conn.unchecked_transaction()?;
        if is_author {
            tx.execute(
                "UPDATE posts SET state = 'deleted', deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
                rusqlite::params![now, id],
            )?;
        } else {
            tx.execute(
                "UPDATE posts SET state = 'removed', public_reason = 'Removed by a moderator.', updated_at = ?1 WHERE id = ?2",
                rusqlite::params![now, id],
            )?;
            record_action(
                &tx,
                Some(&user.id),
                &user.username,
                &author_id,
                Some("post"),
                Some(id),
                "remove_content",
                "removed by a moderator",
                None,
                None,
            )?;
        }
        Store::enqueue_event(&tx, "public", &LiveEvent::PostDeleted { id: id.to_string() })?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(())
    }

    // ---- comments ---------------------------------------------------------------------------

    /// Comments on a post, oldest first. Authors see their held comments with a notice; staff
    /// see everything; other readers only see published comments.
    pub fn comments(&self, viewer: Option<&User>, post_id: &str) -> StoreResult<Vec<CommentView>> {
        let conn = self.conn();
        let post: Option<(String, String)> = conn
            .query_row(
                "SELECT author_id, state FROM posts WHERE id = ?1",
                rusqlite::params![post_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((post_author, state_db)) = post else {
            return Err(StoreError::NotFound("That post does not exist.".into()));
        };
        let state = state_from_db(&state_db);
        if !can_see_post(viewer, &post_author, state) {
            return Err(StoreError::NotFound("That post does not exist.".into()));
        }
        if let Some(v) = viewer {
            if blocked_between(&conn, &v.id, &post_author)? {
                return Err(StoreError::NotFound("That post does not exist.".into()));
            }
        }
        let mut stmt = conn.prepare(&format!(
            "{COMMENT_SELECT} WHERE c.post_id = ?2 ORDER BY c.created_at ASC, c.id ASC LIMIT 500"
        ))?;
        let rows = stmt.query_map(rusqlite::params![viewer_id(viewer), post_id], |row| {
            comment_view_from_row(row, viewer)
        })?;
        let mut out = Vec::new();
        for row in rows {
            let comment = row?;
            let own = viewer.is_some_and(|v| v.id == comment.author.id);
            let staff = is_staff(viewer);
            if comment.state == ContentState::Deleted {
                // Deleted comments stay visible only to staff for audit.
                if !staff {
                    continue;
                }
            } else if comment.state != ContentState::Published && !own && !staff {
                continue;
            }
            if let Some(v) = viewer {
                if !own
                    && (blocked_between(&conn, &v.id, &comment.author.id)?
                        || muted_by(&conn, &v.id, &comment.author.id)?)
                {
                    continue;
                }
            }
            out.push(comment);
        }
        Ok(out)
    }

    /// Adds a comment (or a reply when `parent_id` is set). Locked posts refuse comments, and
    /// replies must share the post. Automated moderation runs first.
    pub fn create_comment(
        &self,
        user: &User,
        post_id: &str,
        draft: CommentDraft,
    ) -> StoreResult<CommentView> {
        require_active(user)?;
        let body = validate_comment(&draft.body).map_err(StoreError::Invalid)?;
        let conn = self.conn();
        let post: Option<(String, String, String, i64)> = conn
            .query_row(
                "SELECT author_id, state, title, locked FROM posts WHERE id = ?1",
                rusqlite::params![post_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((post_author, state_db, post_title, locked)) = post else {
            return Err(StoreError::NotFound("That post does not exist.".into()));
        };
        if state_from_db(&state_db) != ContentState::Published {
            return Err(StoreError::NotFound("That post does not exist.".into()));
        }
        if locked != 0 {
            return Err(StoreError::Forbidden("This post is locked; new comments are closed.".into()));
        }
        if blocked_between(&conn, &user.id, &post_author)? {
            return Err(StoreError::Forbidden("You cannot comment on this post.".into()));
        }
        if let Some(parent_id) = draft.parent_id.as_deref() {
            let parent: Option<(String, String)> = conn
                .query_row(
                    "SELECT post_id, state FROM comments WHERE id = ?1",
                    rusqlite::params![parent_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match parent {
                Some((pid, pstate)) if pid == post_id && pstate == "published" => {}
                _ => return Err(StoreError::Invalid("That comment is not on this post.".into())),
            }
        }
        let mut verdict = classify(&ModerationInput {
            title: "",
            body: &body,
            category: None,
            author_name: &user.username,
            author_role: user.role,
            has_image: false,
            image_hashes: &[],
            blocked_hashes: &self.blocked_hashes,
        });
        apply_trust_hold(&mut verdict, user, &body);
        let state = verdict.state();
        let id = new_id();
        let now = now_ms();
        let verdict_json = serde_json::to_string(&verdict).map_err(|e| StoreError::Internal(e.to_string()))?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO comments (id, post_id, author_id, parent_id, body, state, created_at, updated_at,
                verdict_json, outcome, public_reason, urgent, evidence_hold)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9, ?10, ?11, ?12)",
            rusqlite::params![
                id,
                post_id,
                user.id,
                draft.parent_id,
                body,
                state_to_db(state),
                now,
                verdict_json,
                outcome_to_db(verdict.outcome),
                verdict.public_reason,
                i64::from(verdict.urgent),
                i64::from(verdict.evidence_hold),
            ],
        )?;
        if verdict.evidence_hold {
            let snapshot = serde_json::json!({
                "kind": "comment",
                "id": id,
                "post_id": post_id,
                "post_title": post_title,
                "author": user.username,
                "author_id": user.id,
                "body": body,
                "created_at": now,
                "reasons": verdict.reasons.clone(),
            });
            let reason = verdict.reasons.first().cloned().unwrap_or_else(|| "safety escalation".into());
            hold_evidence(&tx, "comment", &id, snapshot, &reason, "automated")?;
        }
        if state == ContentState::Published {
            tx.execute(
                "UPDATE posts SET comment_count = comment_count + 1,
                        score = reaction_like + reaction_helpful * 2 + comment_count + 1
                 WHERE id = ?1",
                rusqlite::params![post_id],
            )?;
            let public = load_comment(&tx, None, &id)?
                .ok_or_else(|| StoreError::Internal("comment missing".into()))?;
            Store::enqueue_event(&tx, "public", &LiveEvent::CommentCreated(public))?;
            if post_author != user.id {
                notify(
                    &tx,
                    &post_author,
                    NotificationKind::Reply,
                    format!("{} commented on your post \"{}\".", user.display_name, excerpt(&post_title, 40)),
                    Some(post_id),
                )?;
            }
            if let Some(parent_id) = draft.parent_id.as_deref() {
                let parent_author: Option<String> = tx
                    .query_row(
                        "SELECT author_id FROM comments WHERE id = ?1",
                        rusqlite::params![parent_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(parent_author) = parent_author {
                    if parent_author != user.id && parent_author != post_author {
                        notify(
                            &tx,
                            &parent_author,
                            NotificationKind::Reply,
                            format!("{} replied to your comment.", user.display_name),
                            Some(post_id),
                        )?;
                    }
                }
            }
        } else {
            append_audit(
                &tx,
                "automated",
                "Automated moderation",
                auto_action(verdict.outcome),
                &format!("comment:{id}"),
                verdict.reasons.first().map(String::as_str).unwrap_or("held for review"),
                None,
            )?;
            let notice = verdict
                .public_reason
                .clone()
                .unwrap_or_else(|| "This comment is being checked by a moderator.".into());
            notify(&tx, &user.id, NotificationKind::Moderation, notice, Some(post_id))?;
            Store::enqueue_event(&tx, "staff", &LiveEvent::ModerationQueue)?;
        }
        let view = load_comment(&tx, Some(user), &id)?
            .ok_or_else(|| StoreError::Internal("comment missing".into()))?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(view)
    }

    /// Edits one of the caller's own comments; the body is moderated again.
    pub fn edit_comment(&self, user: &User, id: &str, raw_body: &str) -> StoreResult<CommentView> {
        require_active(user)?;
        let body = validate_comment(raw_body).map_err(StoreError::Invalid)?;
        let conn = self.conn();
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT author_id, post_id, state FROM comments WHERE id = ?1",
                rusqlite::params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((author_id, post_id, state_db)) = row else {
            return Err(StoreError::NotFound("That comment does not exist.".into()));
        };
        if author_id != user.id {
            return Err(StoreError::Forbidden("You can only edit your own comments.".into()));
        }
        let state = state_from_db(&state_db);
        if !matches!(state, ContentState::Published | ContentState::Pending | ContentState::Blocked) {
            return Err(StoreError::Conflict("This comment can no longer be edited.".into()));
        }
        let mut verdict = classify(&ModerationInput {
            title: "",
            body: &body,
            category: None,
            author_name: &user.username,
            author_role: user.role,
            has_image: false,
            image_hashes: &[],
            blocked_hashes: &self.blocked_hashes,
        });
        apply_trust_hold(&mut verdict, user, &body);
        let new_state = verdict.state();
        let now = now_ms();
        let verdict_json = serde_json::to_string(&verdict).map_err(|e| StoreError::Internal(e.to_string()))?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE comments SET body = ?1, state = ?2, verdict_json = ?3, outcome = ?4, public_reason = ?5,
                    urgent = ?6, evidence_hold = ?7, updated_at = ?8
             WHERE id = ?9",
            rusqlite::params![
                body,
                state_to_db(new_state),
                verdict_json,
                outcome_to_db(verdict.outcome),
                verdict.public_reason,
                i64::from(verdict.urgent),
                i64::from(verdict.evidence_hold),
                now,
                id
            ],
        )?;
        if verdict.evidence_hold {
            let snapshot = serde_json::json!({
                "kind": "comment", "id": id, "post_id": post_id, "author": user.username,
                "body": body, "created_at": now, "edited": true, "reasons": verdict.reasons.clone(),
            });
            let reason = verdict.reasons.first().cloned().unwrap_or_else(|| "safety escalation".into());
            let already_held: i64 = tx.query_row(
                "SELECT COUNT(*) FROM safety_evidence WHERE target_kind = 'comment' AND target_id = ?1 AND hold_reason = ?2",
                rusqlite::params![id, format!("edit: {reason}")],
                |r| r.get(0),
            )?;
            if already_held == 0 {
                hold_evidence(&tx, "comment", id, snapshot, &format!("edit: {reason}"), "automated")?;
            }
        }
        let was_published = state == ContentState::Published;
        let now_published = new_state == ContentState::Published;
        if was_published && !now_published {
            tx.execute(
                "UPDATE posts SET comment_count = MAX(comment_count - 1, 0),
                        score = reaction_like + reaction_helpful * 2 + MAX(comment_count - 1, 0)
                 WHERE id = ?1",
                rusqlite::params![post_id],
            )?;
            Store::enqueue_event(&tx, "public", &LiveEvent::CommentDeleted { post_id: post_id.clone(), id: id.to_string() })?;
        } else if !was_published && now_published {
            tx.execute(
                "UPDATE posts SET comment_count = comment_count + 1,
                        score = reaction_like + reaction_helpful * 2 + comment_count + 1
                 WHERE id = ?1",
                rusqlite::params![post_id],
            )?;
            let public = load_comment(&tx, None, id)?
                .ok_or_else(|| StoreError::Internal("comment missing".into()))?;
            Store::enqueue_event(&tx, "public", &LiveEvent::CommentCreated(public))?;
        } else if now_published {
            let public = load_comment(&tx, None, id)?
                .ok_or_else(|| StoreError::Internal("comment missing".into()))?;
            Store::enqueue_event(&tx, "public", &LiveEvent::CommentUpdated(public))?;
        }
        if !now_published {
            append_audit(
                &tx,
                "automated",
                "Automated moderation",
                auto_action(verdict.outcome),
                &format!("comment:{id}"),
                "edited comment held by automated moderation",
                None,
            )?;
            let notice = verdict
                .public_reason
                .clone()
                .unwrap_or_else(|| "This comment is being checked by a moderator.".into());
            notify(&tx, &user.id, NotificationKind::Moderation, notice, Some(&post_id))?;
            Store::enqueue_event(&tx, "staff", &LiveEvent::ModerationQueue)?;
        }
        let view = load_comment(&tx, Some(user), id)?
            .ok_or_else(|| StoreError::Internal("comment missing".into()))?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(view)
    }

    /// Deletes a comment. Authors delete their own; staff removal is recorded in the audit log.
    pub fn delete_comment(&self, user: &User, id: &str) -> StoreResult<()> {
        let conn = self.conn();
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT author_id, post_id, state FROM comments WHERE id = ?1",
                rusqlite::params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((author_id, post_id, state_db)) = row else {
            return Err(StoreError::NotFound("That comment does not exist.".into()));
        };
        let state = state_from_db(&state_db);
        if !matches!(state, ContentState::Published | ContentState::Pending | ContentState::Blocked) {
            return Err(StoreError::NotFound("That comment does not exist.".into()));
        }
        let is_author = author_id == user.id;
        if !is_author {
            if !user.role.is_staff() {
                return Err(StoreError::Forbidden("You can only delete your own comments.".into()));
            }
            staff_may_act_on(&conn, user, &author_id)?;
        }
        let was_published = state == ContentState::Published;
        let tx = conn.unchecked_transaction()?;
        if is_author {
            tx.execute(
                "UPDATE comments SET state = 'deleted', updated_at = ?1 WHERE id = ?2",
                rusqlite::params![now_ms(), id],
            )?;
        } else {
            tx.execute(
                "UPDATE comments SET state = 'removed', public_reason = 'Removed by a moderator.', updated_at = ?1 WHERE id = ?2",
                rusqlite::params![now_ms(), id],
            )?;
            record_action(
                &tx,
                Some(&user.id),
                &user.username,
                &author_id,
                Some("comment"),
                Some(id),
                "remove_content",
                "removed by a moderator",
                None,
                None,
            )?;
        }
        if was_published {
            tx.execute(
                "UPDATE posts SET comment_count = MAX(comment_count - 1, 0),
                        score = reaction_like + reaction_helpful * 2 + MAX(comment_count - 1, 0)
                 WHERE id = ?1",
                rusqlite::params![post_id],
            )?;
            Store::enqueue_event(
                &tx,
                "public",
                &LiveEvent::CommentDeleted { post_id, id: id.to_string() },
            )?;
        }
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(())
    }

    // ---- reactions --------------------------------------------------------------------------

    /// Toggles a reaction. Reacting with the same kind removes it; reacting with the other
    /// kind switches it. Counts and the target's score are recomputed from the reaction rows.
    pub fn react(
        &self,
        user: &User,
        target_kind: TargetKind,
        target_id: &str,
        reaction: ReactionKind,
    ) -> StoreResult<ReactionResult> {
        if target_kind == TargetKind::Profile {
            return Err(StoreError::Invalid("Profiles cannot be reacted to.".into()));
        }
        let conn = self.conn();
        let (author_id, post_id, label, published, blocked): (String, Option<String>, String, bool, bool) =
            match target_kind {
                TargetKind::Post => {
                    let row: Option<(String, String, String)> = conn
                        .query_row(
                            "SELECT author_id, state, title FROM posts WHERE id = ?1",
                            rusqlite::params![target_id],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?;
                    let Some((author, state, title)) = row else {
                        return Err(StoreError::NotFound("That post does not exist.".into()));
                    };
                    (
                        author.clone(),
                        Some(target_id.to_string()),
                        format!("your post \"{}\"", excerpt(&title, 40)),
                        state_from_db(&state) == ContentState::Published,
                        blocked_between(&conn, &user.id, &author)?,
                    )
                }
                TargetKind::Comment => {
                    let row: Option<(String, String, String, String)> = conn
                        .query_row(
                            "SELECT c.author_id, c.post_id, c.body, p.state FROM comments c JOIN posts p ON p.id = c.post_id WHERE c.id = ?1",
                            rusqlite::params![target_id],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                        )
                        .optional()?;
                    let Some((author, post, body, pstate)) = row else {
                        return Err(StoreError::NotFound("That comment does not exist.".into()));
                    };
                    let cstate: String = conn.query_row(
                        "SELECT state FROM comments WHERE id = ?1",
                        rusqlite::params![target_id],
                        |r| r.get(0),
                    )?;
                    (
                        author.clone(),
                        Some(post),
                        format!("your comment \"{}\"", excerpt(&body, 30)),
                        state_from_db(&cstate) == ContentState::Published
                            && state_from_db(&pstate) == ContentState::Published,
                        blocked_between(&conn, &user.id, &author)?,
                    )
                }
                TargetKind::Profile => unreachable!(),
            };
        if !published {
            return Err(StoreError::NotFound("That content does not exist.".into()));
        }
        if blocked {
            return Err(StoreError::Forbidden("You cannot react to this account's content.".into()));
        }
        let kind_db = react_kind_to_db(reaction);
        let kind_col = match target_kind {
            TargetKind::Post => "post",
            _ => "comment",
        };
        let existing: Option<String> = conn
            .query_row(
                "SELECT kind FROM reactions WHERE target_kind = ?1 AND target_id = ?2 AND user_id = ?3",
                rusqlite::params![kind_col, target_id, user.id],
                |r| r.get(0),
            )
            .optional()?;
        let tx = conn.unchecked_transaction()?;
        let mut added = false;
        match existing.as_deref() {
            Some(k) if k == kind_db => {
                tx.execute(
                    "DELETE FROM reactions WHERE target_kind = ?1 AND target_id = ?2 AND user_id = ?3",
                    rusqlite::params![kind_col, target_id, user.id],
                )?;
            }
            Some(_) => {
                tx.execute(
                    "UPDATE reactions SET kind = ?1, created_at = ?2 WHERE target_kind = ?3 AND target_id = ?4 AND user_id = ?5",
                    rusqlite::params![kind_db, now_ms(), kind_col, target_id, user.id],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO reactions (target_kind, target_id, user_id, kind, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![kind_col, target_id, user.id, kind_db, now_ms()],
                )?;
                added = true;
            }
        }
        let (like, helpful): (i64, i64) = tx.query_row(
            "SELECT COALESCE(SUM(kind = 'like'), 0), COALESCE(SUM(kind = 'helpful'), 0) FROM reactions WHERE target_kind = ?1 AND target_id = ?2",
            rusqlite::params![kind_col, target_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let score: i64 = if target_kind == TargetKind::Post {
            tx.execute(
                "UPDATE posts SET reaction_like = ?1, reaction_helpful = ?2,
                        score = ?1 + ?2 * 2 + comment_count WHERE id = ?3",
                rusqlite::params![like, helpful, target_id],
            )?;
            tx.query_row("SELECT score FROM posts WHERE id = ?1", rusqlite::params![target_id], |r| r.get(0))?
        } else {
            let new_score = like + helpful * 2;
            tx.execute(
                "UPDATE comments SET reaction_like = ?1, reaction_helpful = ?2, score = ?3 WHERE id = ?4",
                rusqlite::params![like, helpful, new_score, target_id],
            )?;
            new_score
        };
        let now_kind = match existing.as_deref() {
            Some(k) if k == kind_db => None,
            _ => Some(reaction),
        };
        if added && author_id != user.id {
            notify(
                &tx,
                &author_id,
                NotificationKind::Reaction,
                format!("{} reacted to {}.", user.display_name, label),
                post_id.as_deref(),
            )?;
        }
        if target_kind == TargetKind::Post {
            Store::enqueue_event(
                &tx,
                "public",
                &LiveEvent::ReactionUpdated { post_id: target_id.to_string(), score: score.max(0) as u32 },
            )?;
        }
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(ReactionResult {
            target_kind,
            target_id: target_id.to_string(),
            reactions: ReactionSummary { like: like as u32, helpful: helpful as u32 },
            my_reaction: now_kind,
            score: score.max(0) as u32,
        })
    }

    // ---- profiles, block and mute -----------------------------------------------------------

    /// A public profile and its recent posts. Private restriction details are only included for
    /// the account's owner and staff.
    pub fn profile(&self, viewer: Option<&User>, username: &str) -> StoreResult<ProfileView> {
        let conn = self.conn();
        let username = normalize_username(username);
        let target = load_user_by_username(&conn, &username)?
            .ok_or_else(|| StoreError::NotFound("No account has that username.".into()))?;
        let count = count_user_posts(&conn, &target.id)?;
        let mut profile = target.profile(count);
        let is_self = viewer.is_some_and(|v| v.id == target.id);
        let staff = is_staff(viewer);
        if !is_self && !staff {
            profile.restriction = None;
        }
        let (blocked, muted) = match viewer {
            Some(v) => {
                let blocked: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM blocks WHERE blocker_id = ?1 AND blocked_id = ?2",
                    rusqlite::params![v.id, target.id],
                    |r| r.get(0),
                )?;
                let muted: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM mutes WHERE user_id = ?1 AND muted_id = ?2",
                    rusqlite::params![v.id, target.id],
                    |r| r.get(0),
                )?;
                (blocked > 0, muted > 0)
            }
            None => (false, false),
        };
        let hide_posts = viewer.is_some_and(|v| blocked_between(&conn, &v.id, &target.id).unwrap_or(false));
        let mut posts = Vec::new();
        if !hide_posts {
            let mut stmt = conn.prepare(&format!(
                "{POST_SELECT} WHERE p.author_id = ?2 AND p.state = 'published' ORDER BY p.created_at DESC, p.id DESC LIMIT 12"
            ))?;
            let rows = stmt.query_map(rusqlite::params![viewer_id(viewer), target.id], |row| {
                post_view_from_row(row, viewer)
            })?;
            for row in rows {
                posts.push(row?);
            }
        }
        let can_relate = viewer.is_some_and(|v| v.id != target.id);
        Ok(ProfileView {
            profile,
            posts,
            blocked,
            muted,
            can_block: can_relate,
            can_mute: can_relate,
            can_report: can_relate,
        })
    }

    /// Updates the caller's own display name and bio. A bio that looks like contact details is
    /// refused by the same checks posts use.
    pub fn update_me(
        &self,
        user: &User,
        display_name: Option<&str>,
        bio: Option<&str>,
    ) -> StoreResult<Profile> {
        let mut new_display = user.display_name.clone();
        if let Some(name) = display_name {
            new_display = validate_display_name(name, user.role.is_staff()).map_err(StoreError::Invalid)?;
        }
        let mut new_bio = user.bio.clone();
        if let Some(bio) = bio {
            let cleaned = validate_bio(bio).map_err(StoreError::Invalid)?;
            let verdict = classify(&ModerationInput {
                title: "",
                body: &cleaned,
                category: None,
                author_name: &user.username,
                author_role: user.role,
                has_image: false,
                image_hashes: &[],
                blocked_hashes: &[],
            });
            if verdict.outcome.severity() >= ModerationOutcome::Block.severity() {
                return Err(StoreError::Invalid(
                    verdict
                        .public_reason
                        .unwrap_or_else(|| "That bio cannot be saved.".into()),
                ));
            }
            new_bio = cleaned;
        }
        let conn = self.conn();
        conn.execute(
            "UPDATE users SET display_name = ?1, bio = ?2 WHERE id = ?3",
            rusqlite::params![new_display, new_bio, user.id],
        )?;
        let count = count_user_posts(&conn, &user.id)?;
        let mut updated = user.clone();
        updated.display_name = new_display;
        updated.bio = new_bio;
        Ok(updated.profile(count))
    }

    /// Blocks or unblocks another account. Blocking hides each account's posts and comments
    /// from the other and stops new comments or reactions between them.
    pub fn set_block(&self, user: &User, target_id: &str, blocked: bool) -> StoreResult<Relation> {
        let conn = self.conn();
        let target = load_user_by_id(&conn, target_id)?
            .ok_or_else(|| StoreError::NotFound("No account has that id.".into()))?;
        if target.id == user.id {
            return Err(StoreError::Invalid("You cannot block yourself.".into()));
        }
        if blocked {
            conn.execute(
                "INSERT OR IGNORE INTO blocks (blocker_id, blocked_id, created_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![user.id, target.id, now_ms()],
            )?;
        } else {
            conn.execute(
                "DELETE FROM blocks WHERE blocker_id = ?1 AND blocked_id = ?2",
                rusqlite::params![user.id, target.id],
            )?;
        }
        let muted: i64 = conn.query_row(
            "SELECT COUNT(*) FROM mutes WHERE user_id = ?1 AND muted_id = ?2",
            rusqlite::params![user.id, target.id],
            |r| r.get(0),
        )?;
        drop(conn);
        if blocked {
            self.wake();
        }
        Ok(Relation { blocked, muted: muted > 0 })
    }

    /// Mutes or unmutes another account. Muting hides the account's comments from the caller
    /// and stops their notifications, without telling the other account.
    pub fn set_mute(&self, user: &User, target_id: &str, muted: bool) -> StoreResult<Relation> {
        let conn = self.conn();
        let target = load_user_by_id(&conn, target_id)?
            .ok_or_else(|| StoreError::NotFound("No account has that id.".into()))?;
        if target.id == user.id {
            return Err(StoreError::Invalid("You cannot mute yourself.".into()));
        }
        if muted {
            conn.execute(
                "INSERT OR IGNORE INTO mutes (user_id, muted_id, created_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![user.id, target.id, now_ms()],
            )?;
        } else {
            conn.execute(
                "DELETE FROM mutes WHERE user_id = ?1 AND muted_id = ?2",
                rusqlite::params![user.id, target.id],
            )?;
        }
        let blocked: i64 = conn.query_row(
            "SELECT COUNT(*) FROM blocks WHERE blocker_id = ?1 AND blocked_id = ?2",
            rusqlite::params![user.id, target.id],
            |r| r.get(0),
        )?;
        Ok(Relation { blocked: blocked > 0, muted })
    }

    // ---- reports ----------------------------------------------------------------------------

    /// Files a report on a post, comment or profile. Urgent child-safety reports are flagged for
    /// the safety queue. A reporter cannot report their own content or file a duplicate open
    /// report on the same target.
    pub fn file_report(&self, user: &User, draft: ReportDraft) -> StoreResult<ReportAck> {
        let details = validate_details(&draft.details).map_err(StoreError::Invalid)?;
        let conn = self.conn();
        let (target_author_id, _excerpt_text, visible): (String, String, bool) = match draft.target_kind {
            TargetKind::Post => {
                let row: Option<(String, String, String, String)> = conn
                    .query_row(
                        "SELECT author_id, state, title, body FROM posts WHERE id = ?1",
                        rusqlite::params![draft.target_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                let Some((author, state, title, body)) = row else {
                    return Err(StoreError::NotFound("That post does not exist.".into()));
                };
                (
                    author,
                    format!("{} — {}", excerpt(&title, 80), excerpt(&body, 120)),
                    state_from_db(&state) == ContentState::Published,
                )
            }
            TargetKind::Comment => {
                let row: Option<(String, String, String, String)> = conn
                    .query_row(
                        "SELECT c.author_id, c.state, p.state, c.body FROM comments c JOIN posts p ON p.id = c.post_id WHERE c.id = ?1",
                        rusqlite::params![draft.target_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                let Some((author, cstate, pstate, body)) = row else {
                    return Err(StoreError::NotFound("That comment does not exist.".into()));
                };
                (
                    author,
                    excerpt(&body, 160),
                    state_from_db(&cstate) == ContentState::Published
                        && state_from_db(&pstate) == ContentState::Published,
                )
            }
            TargetKind::Profile => {
                let target = load_user_by_id(&conn, &draft.target_id)?
                    .ok_or_else(|| StoreError::NotFound("No account has that id.".into()))?;
                (
                    target.id.clone(),
                    format!("Profile: {} (@{}) {}", target.display_name, target.username, excerpt(&target.bio, 100)),
                    true,
                )
            }
        };
        if !visible && !is_staff(Some(user)) && target_author_id != user.id {
            return Err(StoreError::NotFound("That content does not exist.".into()));
        }
        if target_author_id == user.id {
            return Err(StoreError::Invalid("You cannot report your own content or profile.".into()));
        }
        let open: i64 = conn.query_row(
            "SELECT COUNT(*) FROM reports WHERE reporter_id = ?1 AND target_kind = ?2 AND target_id = ?3
               AND status IN ('received','reviewing','escalated')",
            rusqlite::params![user.id, target_kind_to_db(draft.target_kind), draft.target_id],
            |r| r.get(0),
        )?;
        if open > 0 {
            return Err(StoreError::Conflict("You have already reported this. It is still in the queue.".into()));
        }
        let id = new_id();
        let now = now_ms();
        let urgent = draft.reason.urgent();
        let status = ReportStatus::Received;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO reports (id, reporter_id, target_kind, target_id, target_author_id, reason,
                details, status, created_at, updated_at, urgent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10)",
            rusqlite::params![
                id,
                user.id,
                target_kind_to_db(draft.target_kind),
                draft.target_id,
                target_author_id,
                draft.reason.slug(),
                details,
                report_status_to_db(status),
                now,
                i64::from(urgent),
            ],
        )?;
        append_audit(
            &tx,
            &user.id,
            &user.username,
            if urgent { "report_filed_urgent" } else { "report_filed" },
            &format!("report:{id}"),
            draft.reason.slug(),
            None,
        )?;
        Store::enqueue_event(&tx, "staff", &LiveEvent::ModerationQueue)?;
        tx.commit()?;
        drop(conn);
        self.wake();
        let message = if urgent {
            "Thank you. This has gone straight to the safety queue for urgent review. If a child is in immediate danger, contact local emergency services as well."
        } else {
            "Thank you. A moderator will review this. You can follow its status under Reports."
        };
        Ok(ReportAck {
            id,
            status,
            message: message.to_string(),
        })
    }

    /// The caller's own reports, with status and a generic resolution only.
    pub fn my_reports(&self, user: &User) -> StoreResult<Vec<MyReport>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT r.id, r.target_kind, r.target_id, r.reason, r.status, r.created_at, r.updated_at,
                    r.public_resolution,
                    CASE r.target_kind
                        WHEN 'post' THEN COALESCE((SELECT title FROM posts WHERE id = r.target_id), '(content no longer available)')
                        WHEN 'comment' THEN COALESCE((SELECT substr(body, 1, 100) FROM comments WHERE id = r.target_id), '(content no longer available)')
                        ELSE COALESCE((SELECT 'Profile: ' || display_name || ' (@' || username || ')' FROM users WHERE id = r.target_id), '(profile no longer available)')
                    END
             FROM reports r WHERE r.reporter_id = ?1 ORDER BY r.created_at DESC, r.id DESC LIMIT 100",
        )?;
        let rows = stmt.query_map(rusqlite::params![user.id], |r| {
            Ok(MyReport {
                id: r.get(0)?,
                target_kind: target_kind_from_db(&r.get::<_, String>(1)?),
                target_excerpt: r.get(7)?,
                reason: report_reason_from_db(&r.get::<_, String>(3)?),
                status: report_status_from_db(&r.get::<_, String>(4)?),
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
                public_resolution: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

// ---- shared helpers ---------------------------------------------------------------------------

fn escape_like(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Splits a cursor into its numeric keys and the trailing id.
fn parse_cursor_parts(cursor: &str, parts: usize) -> Option<(Vec<i64>, String)> {
    let fields: Vec<&str> = cursor.split(':').collect();
    if fields.len() != parts + 1 {
        return None;
    }
    let id = fields[parts].to_string();
    if id.is_empty() || id.len() > 40 {
        return None;
    }
    let mut nums = Vec::with_capacity(parts);
    for field in &fields[..parts] {
        nums.push(field.parse::<i64>().ok()?);
    }
    Some((nums, id))
}

fn auto_action(outcome: ModerationOutcome) -> &'static str {
    match outcome {
        ModerationOutcome::Approve => "auto_approve",
        ModerationOutcome::Review => "auto_hold",
        ModerationOutcome::Block => "auto_block",
        ModerationOutcome::Escalate => "auto_escalate",
    }
}

pub(crate) fn outcome_to_db(outcome: ModerationOutcome) -> &'static str {
    match outcome {
        ModerationOutcome::Approve => "approve",
        ModerationOutcome::Review => "review",
        ModerationOutcome::Block => "block",
        ModerationOutcome::Escalate => "escalate",
    }
}

/// Refuses a staff action against an account with an equal or higher role.
pub(crate) fn staff_may_act_on(conn: &Connection, actor: &User, target_user_id: &str) -> StoreResult<()> {
    if actor.id == target_user_id {
        return Err(StoreError::Forbidden(
            "You cannot take moderation action against yourself.".into(),
        ));
    }
    let target = load_user_by_id(conn, target_user_id)?
        .ok_or_else(|| StoreError::NotFound("No account has that id.".into()))?;
    let allowed = match actor.role {
        Role::User => false,
        Role::Moderator => target.role == Role::User,
        Role::Administrator => target.role != Role::Administrator,
    };
    if !allowed {
        return Err(StoreError::Forbidden(
            "A moderator cannot act on another staff member's account.".into(),
        ));
    }
    Ok(())
}

/// Writes one row of the moderation action history and returns its id. `report_id` links the
/// action to a report when it came from resolving one.
pub(crate) fn record_action(
    conn: &Connection,
    moderator_id: Option<&str>,
    moderator_name: &str,
    target_user_id: &str,
    target_kind: Option<&str>,
    target_id: Option<&str>,
    action: &str,
    reason: &str,
    expires_at: Option<i64>,
    report_id: Option<&str>,
) -> StoreResult<String> {
    let id = new_id();
    conn.execute(
        "INSERT INTO moderation_actions (id, moderator_id, moderator_name, target_user_id, target_kind,
            target_id, action, reason, created_at, expires_at, report_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        rusqlite::params![
            id,
            moderator_id,
            moderator_name,
            target_user_id,
            target_kind,
            target_id,
            action,
            reason,
            now_ms(),
            expires_at,
            report_id
        ],
    )?;
    Ok(id)
}

/// Inserts an announcement notification for every active account except its author.
fn announce(conn: &Connection, post_id: &str, title: &str, author_id: &str) -> StoreResult<()> {
    let mut stmt = conn.prepare("SELECT id FROM users WHERE id != ?1 AND status = 'active' LIMIT 5000")?;
    let ids: Vec<String> = stmt
        .query_map(rusqlite::params![author_id], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for id in ids {
        notify(
            conn,
            &id,
            NotificationKind::Announcement,
            format!("New Dusk announcement: {}", excerpt(title, 60)),
            Some(post_id),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), vec![]).unwrap();
        (dir, store)
    }

    fn account(store: &Store, name: &str) -> User {
        let session = store
            .register(name, &format!("Player {name}"), "correct horse battery")
            .unwrap();
        store.user_for_token(&session.token).unwrap()
    }

    fn draft(category: Category, title: &str, body: &str) -> PostDraft {
        PostDraft {
            category,
            title: title.into(),
            body: body.into(),
            attachment_id: None,
            server: None,
            lfg: None,
        }
    }

    #[test]
    fn cursor_helpers_round_trip() {
        assert_eq!(parse_cursor_parts("100:abc", 1), Some((vec![100], "abc".to_string())));
        assert_eq!(
            parse_cursor_parts("5:100:abc", 2),
            Some((vec![5, 100], "abc".to_string()))
        );
        assert!(parse_cursor_parts("nonsense", 2).is_none());
    }

    #[test]
    fn posts_are_moderated_before_they_appear() {
        let (_d, store) = store();
        let user = account(&store, "alice");
        let clean = store
            .create_post(&user, draft(Category::Discussions, "My lighthouse", "Building a lighthouse in survival."))
            .unwrap();
        assert_eq!(clean.state, ContentState::Published);
        let feed = store.feed(None, &FeedQuery::default()).unwrap();
        assert_eq!(feed.posts.len(), 1);

        let blocked = store
            .create_post(&user, draft(Category::Discussions, "free stuff", "free onlyfans nudes, dm me"))
            .unwrap();
        assert_ne!(blocked.state, ContentState::Published);
        assert!(blocked.moderation.is_some());
        let feed = store.feed(None, &FeedQuery::default()).unwrap();
        assert_eq!(feed.posts.len(), 1);
        // The author can still see their own held post with the public notice.
        assert!(store.get_post(Some(&user), &blocked.id).is_ok());
        // Others cannot.
        let bob = account(&store, "bob");
        assert!(store.get_post(Some(&bob), &blocked.id).is_err());
    }

    #[test]
    fn feed_paginates_and_searches() {
        let (_d, store) = store();
        let user = account(&store, "alice");
        for i in 0..5 {
            store
                .create_post(&user, draft(Category::Questions, &format!("Question number {i}"), "how do redstone clocks work"))
                .unwrap();
        }
        let page = store
            .feed(None, &FeedQuery { limit: 2, ..Default::default() })
            .unwrap();
        assert_eq!(page.posts.len(), 2);
        let cursor = page.next_cursor.clone().unwrap();
        let next = store
            .feed(None, &FeedQuery { limit: 2, cursor: Some(cursor), ..Default::default() })
            .unwrap();
        assert_eq!(next.posts.len(), 2);
        assert_ne!(page.posts[0].id, next.posts[0].id);
        let found = store
            .feed(None, &FeedQuery { q: "number 3".into(), ..Default::default() })
            .unwrap();
        assert_eq!(found.posts.len(), 1);
        let none = store
            .feed(None, &FeedQuery { category: Some(Category::Servers), ..Default::default() })
            .unwrap();
        assert!(none.posts.is_empty());
    }

    #[test]
    fn new_account_links_are_held_and_edits_rerun_checks() {
        let (_d, store) = store();
        let user = account(&store, "alice");
        let post = store
            .create_post(&user, draft(Category::Modding, "My mod", "Download it at https://example.com/mod"))
            .unwrap();
        assert_eq!(post.state, ContentState::Pending);
        let edited = store
            .edit_post(&user, &post.id, PostEdit { title: "My mod".into(), body: "It adds lanterns.".into() })
            .unwrap();
        assert_eq!(edited.state, ContentState::Published);
        let bad = store
            .edit_post(&user, &post.id, PostEdit { title: "My mod".into(), body: "free minecraft account, verify your account".into() })
            .unwrap();
        assert_eq!(bad.state, ContentState::Blocked);
        let feed = store.feed(None, &FeedQuery::default()).unwrap();
        assert!(feed.posts.is_empty());
    }

    #[test]
    fn comments_replies_reactions_and_locking() {
        let (_d, store) = store();
        let alice = account(&store, "alice");
        let bob = account(&store, "bob");
        let post = store
            .create_post(&alice, draft(Category::Discussions, "Hello", "first post here"))
            .unwrap();
        let c1 = store
            .create_comment(&bob, &post.id, CommentDraft { body: "Nice post".into(), parent_id: None })
            .unwrap();
        assert_eq!(c1.state, ContentState::Published);
        let reply = store
            .create_comment(&alice, &post.id, CommentDraft { body: "Thanks!".into(), parent_id: Some(c1.id.clone()) })
            .unwrap();
        assert_eq!(reply.parent_id.as_deref(), Some(c1.id.as_str()));
        let comments = store.comments(Some(&alice), &post.id).unwrap();
        assert_eq!(comments.len(), 2);
        let fresh = store.get_post(Some(&alice), &post.id).unwrap();
        assert_eq!(fresh.comment_count, 2);

        let r = store.react(&alice, TargetKind::Post, &post.id, ReactionKind::Like).unwrap();
        assert_eq!(r.reactions.like, 1);
        assert_eq!(r.my_reaction, Some(ReactionKind::Like));
        let r = store.react(&alice, TargetKind::Post, &post.id, ReactionKind::Helpful).unwrap();
        assert_eq!(r.reactions.like, 0);
        assert_eq!(r.reactions.helpful, 1);
        let r = store.react(&alice, TargetKind::Post, &post.id, ReactionKind::Helpful).unwrap();
        assert_eq!(r.reactions.helpful, 0);
        assert!(r.my_reaction.is_none());

        let held = store
            .create_comment(&bob, &post.id, CommentDraft { body: "mail me at bob@example.com".into(), parent_id: None })
            .unwrap();
        assert_eq!(held.state, ContentState::Blocked);
        let comments = store.comments(Some(&bob), &post.id).unwrap();
        assert_eq!(comments.len(), 3);
        assert!(comments.iter().any(|c| c.id == held.id && c.moderation.is_some()));
        let public = store.comments(None, &post.id).unwrap();
        assert_eq!(public.len(), 2);
    }

    #[test]
    fn blocks_and_mutes_hide_content() {
        let (_d, store) = store();
        let alice = account(&store, "alice");
        let bob = account(&store, "bob");
        let post = store
            .create_post(&bob, draft(Category::Discussions, "Bob's post", "hello from bob"))
            .unwrap();
        store
            .create_comment(&bob, &post.id, CommentDraft { body: "bob comments".into(), parent_id: None })
            .unwrap();
        store.set_block(&alice, &bob.id, true).unwrap();
        let feed = store.feed(Some(&alice), &FeedQuery::default()).unwrap();
        assert!(feed.posts.is_empty());
        assert!(store.get_post(Some(&alice), &post.id).is_err());
        // Bob still sees his own content; Alice is hidden from him as well.
        let feed = store.feed(Some(&bob), &FeedQuery::default()).unwrap();
        assert_eq!(feed.posts.len(), 1);
        store.set_block(&alice, &bob.id, false).unwrap();
        store.set_mute(&alice, &bob.id, true).unwrap();
        let feed = store.feed(Some(&alice), &FeedQuery::default()).unwrap();
        assert_eq!(feed.posts.len(), 1);
        let comments = store.comments(Some(&alice), &post.id).unwrap();
        assert!(comments.is_empty());
        let comments = store.comments(Some(&bob), &post.id).unwrap();
        assert_eq!(comments.len(), 1);
    }

    #[test]
    fn reports_are_deduplicated_and_private() {
        let (_d, store) = store();
        let alice = account(&store, "alice");
        let bob = account(&store, "bob");
        let post = store
            .create_post(&bob, draft(Category::Discussions, "Look", "ordinary looking post"))
            .unwrap();
        let ack = store
            .file_report(&alice, ReportDraft { target_kind: TargetKind::Post, target_id: post.id.clone(), reason: ReportReason::Spam, details: "repeated".into() })
            .unwrap();
        assert_eq!(ack.status, ReportStatus::Received);
        assert!(store
            .file_report(&alice, ReportDraft { target_kind: TargetKind::Post, target_id: post.id.clone(), reason: ReportReason::Spam, details: String::new() })
            .is_err());
        assert!(store
            .file_report(&bob, ReportDraft { target_kind: TargetKind::Post, target_id: post.id.clone(), reason: ReportReason::Spam, details: String::new() })
            .is_err());
        let mine = store.my_reports(&alice).unwrap();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].status, ReportStatus::Received);
        let urgent = store
            .file_report(&alice, ReportDraft { target_kind: TargetKind::Profile, target_id: bob.id.clone(), reason: ReportReason::GroomingExploitation, details: "asked to move to snapchat".into() })
            .unwrap();
        assert!(urgent.message.contains("safety"));
    }

    #[test]
    fn profile_hides_restrictions_from_others() {
        let (_d, store) = store();
        let alice = account(&store, "alice");
        let bob = account(&store, "bob");
        store
            .create_post(&alice, draft(Category::Discussions, "Alice here", "hello"))
            .unwrap();
        let profile = store.profile(Some(&bob), "alice").unwrap();
        assert_eq!(profile.posts.len(), 1);
        assert!(profile.can_block && profile.can_report);
        let own = store.profile(Some(&alice), "alice").unwrap();
        assert!(!own.can_block);
        let updated = store.update_me(&alice, Some("Alice A"), Some("I build redstone things.")).unwrap();
        assert_eq!(updated.display_name, "Alice A");
        assert!(store.update_me(&alice, Some("Dusk Team"), None).is_err());
        assert!(store.update_me(&alice, None, Some("mail me at alice@example.com")).is_err());
    }
}
