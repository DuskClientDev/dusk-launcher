//! The staff side of the community: moderation queues, reports, user actions, appeals, the
//! audit chain and safety evidence. Every function checks the caller's role itself, so a
//! missing route guard is not the only thing standing between a member and the dashboard.

use super::content::{
    hold_evidence, load_comment, load_post, record_action, staff_may_act_on,
};
use super::*;
use crate::model::{
    clean_text, excerpt, AppealDecision, AppealDraft, AppealStatus, AppealView, AuditEntry,
    AuditVerification, ContentState, EvidenceEntry, ModOverview, ModReport, ModUser, MyAction,
    QueueItem, ReportAck, ReportContext, ReportStatus, ResolveReport, TargetKind, UserAction,
};
use rusqlite::{params, Connection, OptionalExtension, Row};

const AUDIT_SELECT: &str = "
SELECT a.id, a.actor_name, a.action, a.subject, a.reason, a.created_at,
       COALESCE((SELECT ma.reversed FROM moderation_actions ma WHERE ma.id = a.action_id), 0),
       a.hash, a.action_id
FROM audit_log a
";

fn audit_from_row(r: &Row<'_>) -> rusqlite::Result<AuditEntry> {
    Ok(AuditEntry {
        id: r.get(0)?,
        actor: r.get(1)?,
        action: r.get(2)?,
        subject: r.get(3)?,
        reason: r.get(4)?,
        created_at: r.get(5)?,
        reversed: r.get::<_, i64>(6)? != 0,
        hash: r.get(7)?,
        action_id: r.get(8)?,
    })
}

fn recent_audit(conn: &Connection, limit: usize) -> StoreResult<Vec<AuditEntry>> {
    let mut stmt = conn.prepare(&format!("{AUDIT_SELECT} ORDER BY a.seq DESC LIMIT ?1"))?;
    let rows = stmt.query_map(params![limit.min(200) as i64], audit_from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn audit_for_subject(conn: &Connection, subject: &str, limit: usize) -> StoreResult<Vec<AuditEntry>> {
    let mut stmt = conn.prepare(&format!(
        "{AUDIT_SELECT} WHERE a.subject = ?1 ORDER BY a.seq DESC LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![subject, limit.min(50) as i64], audit_from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn parse_verdict(text: &str) -> Verdict {
    serde_json::from_str(text).unwrap_or_default()
}

fn kind_db(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Post => "post",
        TargetKind::Comment => "comment",
        TargetKind::Profile => "profile",
    }
}

fn content_subject(kind: &str, id: &str) -> String {
    format!("{kind}:{id}")
}

/// One row of `moderation_actions`, used when reversing an action.
struct ActionRow {
    id: String,
    moderator_id: Option<String>,
    target_user_id: String,
    target_kind: Option<String>,
    target_id: Option<String>,
    action: String,
    created_at: i64,
    reversed: bool,
    report_id: Option<String>,
}

fn load_action(conn: &Connection, id: &str) -> StoreResult<Option<ActionRow>> {
    conn.query_row(
        "SELECT id, moderator_id, target_user_id, target_kind, target_id, action, created_at, reversed, report_id
         FROM moderation_actions WHERE id = ?1",
        params![id],
        |r| {
            Ok(ActionRow {
                id: r.get(0)?,
                moderator_id: r.get(1)?,
                target_user_id: r.get(2)?,
                target_kind: r.get(3)?,
                target_id: r.get(4)?,
                action: r.get(5)?,
                created_at: r.get(6)?,
                reversed: r.get::<_, i64>(7)? != 0,
                report_id: r.get(8)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

/// Summary text describing where a report's target stands right now, plus the context a
/// moderator needs. Never includes an IP or private account data.
struct TargetInfo {
    excerpt: String,
    state: ContentState,
    author_id: String,
    context: Vec<ReportContext>,
}

fn build_target_info(conn: &Connection, kind: TargetKind, id: &str) -> StoreResult<TargetInfo> {
    match kind {
        TargetKind::Post => {
            let row: Option<(String, String, String, i64, String)> = conn
                .query_row(
                    "SELECT p.author_id, p.state, p.title, p.created_at, u.username
                     FROM posts p JOIN users u ON u.id = p.author_id WHERE p.id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;
            let Some((author_id, state_db, title, created_at, username)) = row else {
                return Ok(TargetInfo {
                    excerpt: "(content no longer available)".into(),
                    state: ContentState::Removed,
                    author_id: String::new(),
                    context: Vec::new(),
                });
            };
            let mut context = vec![ReportContext {
                label: format!("Reported post by @{username}"),
                author: username.clone(),
                body: format!("{title}\n\n{}", post_body(conn, id)?),
                created_at,
                state: state_from_db(&state_db),
            }];
            let mut stmt = conn.prepare(
                "SELECT c.created_at, c.body, c.state, u.username FROM comments c JOIN users u ON u.id = c.author_id
                 WHERE c.post_id = ?1 AND c.state != 'deleted' ORDER BY c.created_at DESC LIMIT 3",
            )?;
            let comments: Vec<(i64, String, String, String)> = stmt
                .query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            for (created_at, body, state, username) in comments.into_iter().rev() {
                context.push(ReportContext {
                    label: "Comment on the post".into(),
                    author: username,
                    body: excerpt(&body, 400),
                    created_at,
                    state: state_from_db(&state),
                });
            }
            Ok(TargetInfo {
                excerpt: format!("{title} — {}", excerpt(&post_body(conn, id)?, 160)),
                state: state_from_db(&state_db),
                author_id,
                context,
            })
        }
        TargetKind::Comment => {
            let row: Option<(String, String, String, String, i64, String, String, String, String)> = conn
                .query_row(
                    "SELECT c.author_id, c.state, c.body, p.id, c.created_at, u.username, p.title, p.state, p.author_id
                     FROM comments c JOIN posts p ON p.id = c.post_id JOIN users u ON u.id = c.author_id
                     WHERE c.id = ?1",
                    params![id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                            r.get(8)?,
                        ))
                    },
                )
                .optional()?;
            let Some((author_id, state_db, body, post_id, created_at, username, post_title, post_state, post_author)) = row else {
                return Ok(TargetInfo {
                    excerpt: "(content no longer available)".into(),
                    state: ContentState::Removed,
                    author_id: String::new(),
                    context: Vec::new(),
                });
            };
            let post_author_name: String = conn
                .query_row("SELECT username FROM users WHERE id = ?1", params![post_author], |r| r.get(0))
                .optional()?
                .unwrap_or_else(|| "(deleted account)".into());
            let post_created: i64 = conn
                .query_row("SELECT created_at FROM posts WHERE id = ?1", params![post_id], |r| r.get(0))
                .optional()?
                .unwrap_or(created_at);
            let mut context = vec![
                ReportContext {
                    label: format!("Post by @{post_author_name}: {post_title}"),
                    author: post_author_name,
                    body: excerpt(&post_body(conn, &post_id)?, 800),
                    created_at: post_created,
                    state: state_from_db(&post_state),
                },
                ReportContext {
                    label: format!("Reported comment by @{username}"),
                    author: username.clone(),
                    body: body.clone(),
                    created_at,
                    state: state_from_db(&state_db),
                },
            ];
            let mut stmt = conn.prepare(
                "SELECT c.created_at, c.body, c.state, u.username, c.id FROM comments c JOIN users u ON u.id = c.author_id
                 WHERE c.post_id = ?1 AND c.id != ?2 AND c.state != 'deleted' ORDER BY c.created_at DESC LIMIT 3",
            )?;
            let others: Vec<(i64, String, String, String, String)> = stmt
                .query_map(params![post_id, id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            for (created_at, body, state, username, _cid) in others.into_iter().rev() {
                context.push(ReportContext {
                    label: "Another comment on the post".into(),
                    author: username,
                    body: excerpt(&body, 400),
                    created_at,
                    state: state_from_db(&state),
                });
            }
            Ok(TargetInfo {
                excerpt: excerpt(&body, 160),
                state: state_from_db(&state_db),
                author_id,
                context,
            })
        }
        TargetKind::Profile => {
            let row: Option<(String, String, String, i64, String, String)> = conn
                .query_row(
                    "SELECT id, username, display_name, created_at, bio, status FROM users WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()?;
            let Some((author_id, username, display_name, created_at, bio, status_db)) = row else {
                return Ok(TargetInfo {
                    excerpt: "(profile no longer available)".into(),
                    state: ContentState::Removed,
                    author_id: String::new(),
                    context: Vec::new(),
                });
            };
            let state = if status_from_db(&status_db) == AccountStatus::Active {
                ContentState::Published
            } else {
                ContentState::Removed
            };
            let mut context = vec![ReportContext {
                label: "Reported profile".into(),
                author: username.clone(),
                body: format!("{display_name} (@{username})\n{}", if bio.is_empty() { "(no bio)" } else { &bio }),
                created_at,
                state,
            }];
            let mut stmt = conn.prepare(
                "SELECT created_at, title, state, author_id FROM posts
                 WHERE author_id = ?1 AND state != 'deleted' ORDER BY created_at DESC LIMIT 3",
            )?;
            let posts: Vec<(i64, String, String, String)> = stmt
                .query_map(params![author_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            for (created_at, title, state, _) in posts.into_iter().rev() {
                context.push(ReportContext {
                    label: "Recent post by this account".into(),
                    author: username.clone(),
                    body: title,
                    created_at,
                    state: state_from_db(&state),
                });
            }
            Ok(TargetInfo {
                excerpt: format!("Profile: {display_name} (@{username})"),
                state,
                author_id,
                context,
            })
        }
    }
}

fn post_body(conn: &Connection, id: &str) -> StoreResult<String> {
    let body: Option<String> = conn
        .query_row("SELECT body FROM posts WHERE id = ?1", params![id], |r| r.get(0))
        .optional()?;
    Ok(body.unwrap_or_default())
}

struct ReportRow {
    id: String,
    reporter_id: String,
    reporter: String,
    target_kind: TargetKind,
    target_id: String,
    target_author_id: String,
    reason: ReportReason,
    details: String,
    status: ReportStatus,
    created_at: i64,
    urgent: bool,
    assigned_to: Option<String>,
}

fn load_report_row(conn: &Connection, id: &str) -> StoreResult<Option<ReportRow>> {
    conn.query_row(
        "SELECT r.id, r.reporter_id, u.username, r.target_kind, r.target_id, r.target_author_id,
                r.reason, r.details, r.status, r.created_at, r.urgent, r.assigned_to
         FROM reports r JOIN users u ON u.id = r.reporter_id WHERE r.id = ?1",
        params![id],
        |r| {
            Ok(ReportRow {
                id: r.get(0)?,
                reporter_id: r.get(1)?,
                reporter: r.get(2)?,
                target_kind: target_kind_from_db(&r.get::<_, String>(3)?),
                target_id: r.get(4)?,
                target_author_id: r.get(5)?,
                reason: report_reason_from_db(&r.get::<_, String>(6)?),
                details: r.get(7)?,
                status: report_status_from_db(&r.get::<_, String>(8)?),
                created_at: r.get(9)?,
                urgent: r.get::<_, i64>(10)? != 0,
                assigned_to: r.get(11)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

fn username_of(conn: &Connection, id: &str) -> StoreResult<Option<String>> {
    Ok(conn
        .query_row("SELECT username FROM users WHERE id = ?1", params![id], |r| r.get(0))
        .optional()?)
}

/// A moderator's own action against an account. Returns the new action id. `target_kind` and
/// `target_id` describe the content a report was about, when this came from resolving one.
fn apply_account_action(
    conn: &Connection,
    actor: &User,
    target: &User,
    action: &str,
    reason: &str,
    hours: Option<u32>,
    target_kind: Option<&str>,
    target_id: Option<&str>,
    report_id: Option<&str>,
) -> StoreResult<String> {
    let now = now_ms();
    let (expires_at, audit_action, notice): (Option<i64>, &str, Option<String>) = match action {
        "warn" => (
            None,
            "warn_user",
            Some(format!(
                "A moderator warned your account: {reason}. You can appeal under Safety."
            )),
        ),
        "suspend" => {
            let hours = hours.ok_or_else(|| {
                StoreError::Invalid("Choose a suspension between 1 and 720 hours.".into())
            })?;
            if !(1..=720).contains(&hours) {
                return Err(StoreError::Invalid(
                    "Choose a suspension between 1 and 720 hours.".into(),
                ));
            }
            let until = now + i64::from(hours) * HOUR_MS;
            (
                Some(until),
                "suspend_user",
                Some(format!(
                    "Your account has been suspended for {hours} hours: {reason}. You can appeal under Safety."
                )),
            )
        }
        "ban" => (
            None,
            "ban_user",
            Some(format!(
                "Your account has been banned: {reason}. You can submit an appeal under Safety."
            )),
        ),
        "restore" => (
            None,
            "user_restored",
            Some("A moderator restored your account. You can post again.".to_string()),
        ),
        "note" => (None, "moderator_note", None),
        other => {
            return Err(StoreError::Invalid(format!(
                "Unknown account action: {other}"
            )));
        }
    };
    let action_id = record_action(
        conn,
        Some(&actor.id),
        &actor.username,
        &target.id,
        target_kind,
        target_id,
        action,
        reason,
        expires_at,
        report_id,
    )?;
    match action {
        "warn" => {
            conn.execute(
                "UPDATE users SET restriction_action = 'warn', restriction_reason = ?1, restriction_at = ?2,
                        restriction_until = NULL WHERE id = ?3",
                params![reason, now, target.id],
            )?;
        }
        "suspend" => {
            conn.execute(
                "UPDATE users SET status = 'suspended', restriction_action = 'suspend', restriction_reason = ?1,
                        restriction_at = ?2, restriction_until = ?3 WHERE id = ?4",
                params![reason, now, expires_at, target.id],
            )?;
        }
        "ban" => {
            conn.execute(
                "UPDATE users SET status = 'banned', restriction_action = 'ban', restriction_reason = ?1,
                        restriction_at = ?2, restriction_until = NULL WHERE id = ?3",
                params![reason, now, target.id],
            )?;
        }
        "restore" => {
            conn.execute(
                "UPDATE users SET status = 'active', restriction_action = NULL, restriction_reason = '',
                        restriction_until = NULL, restriction_at = NULL WHERE id = ?1",
                params![target.id],
            )?;
        }
        _ => {}
    }
    append_audit(
        conn,
        &actor.id,
        &actor.username,
        audit_action,
        &format!("user:{}", target.id),
        reason,
        Some(&action_id),
    )?;
    if let Some(notice) = notice {
        notify(conn, &target.id, NotificationKind::Moderation, notice, None)?;
    }
    Ok(action_id)
}

/// Reverses an earlier moderation action: marks the row reversed (the action table is history,
/// the audit log stays append-only), writes a new `reverse` action and applies the effect.
/// The caller has already checked that `actor` may review the original moderator's work.
fn reverse_original(
    conn: &Connection,
    actor: &User,
    original: &ActionRow,
    reason: &str,
) -> StoreResult<String> {
    if original.reversed {
        return Err(StoreError::Conflict("That action was already reversed.".into()));
    }
    let now = now_ms();
    let changed = conn.execute(
        "UPDATE moderation_actions SET reversed = 1, reversed_by = ?1, reversed_at = ?2 WHERE id = ?3 AND reversed = 0",
        params![actor.id, now, original.id],
    )?;
    if changed == 0 {
        return Err(StoreError::Conflict("That action was already reversed.".into()));
    }
    let reversal_id = record_action(
        conn,
        Some(&actor.id),
        &actor.username,
        &original.target_user_id,
        original.target_kind.as_deref(),
        original.target_id.as_deref(),
        "reverse",
        &format!("reversed {}: {reason}", original.action),
        None,
        original.report_id.as_deref(),
    )?;
    append_audit(
        conn,
        &actor.id,
        &actor.username,
        "action_reversed",
        &format!("user:{}", original.target_user_id),
        &format!("reversed {} ({reason})", original.action),
        Some(&reversal_id),
    )?;
    // Lift the account restriction if it is still the one this action applied.
    let restriction_matches = match original.action.as_str() {
        "warn" => "warn",
        "suspend" => "suspend",
        "ban" => "ban",
        _ => "",
    };
    if !restriction_matches.is_empty() {
        let row: Option<(Option<String>, Option<i64>)> = conn
            .query_row(
                "SELECT restriction_action, restriction_at FROM users WHERE id = ?1",
                params![original.target_user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if matches!(row, Some((Some(ref a), Some(at))) if a == restriction_matches && at == original.created_at)
        {
            conn.execute(
                "UPDATE users SET status = 'active', restriction_action = NULL, restriction_reason = '',
                        restriction_until = NULL, restriction_at = NULL WHERE id = ?1",
                params![original.target_user_id],
            )?;
        }
    }
    // Undo or restore content, depending on what the original action did.
    if let (Some(kind), Some(target_id)) = (original.target_kind.as_deref(), original.target_id.as_deref()) {
        match (original.action.as_str(), kind) {
            ("remove_content" | "block_content" | "escalate_content", "post") => {
                let changed = conn.execute(
                    "UPDATE posts SET state = 'published', public_reason = NULL, updated_at = ?1
                     WHERE id = ?2 AND state IN ('removed','blocked')",
                    params![now, target_id],
                )?;
                if changed > 0 {
                    if let Some(view) = load_post(conn, None, target_id)? {
                        Store::enqueue_event(conn, "public", &LiveEvent::PostUpdated(view))?;
                    }
                }
            }
            ("remove_content" | "block_content" | "escalate_content", "comment") => {
                let row: Option<(String, String)> = conn
                    .query_row(
                        "SELECT post_id, state FROM comments WHERE id = ?1",
                        params![target_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                if let Some((post_id, state)) = row {
                    if state == "removed" || state == "blocked" {
                        let post_state: Option<String> = conn
                            .query_row("SELECT state FROM posts WHERE id = ?1", params![post_id], |r| r.get(0))
                            .optional()?;
                        conn.execute(
                            "UPDATE comments SET state = 'published', public_reason = NULL, updated_at = ?1 WHERE id = ?2",
                            params![now, target_id],
                        )?;
                        if post_state.as_deref() == Some("published") {
                            conn.execute(
                                "UPDATE posts SET comment_count = comment_count + 1,
                                        score = reaction_like + reaction_helpful * 2 + comment_count + 1 WHERE id = ?1",
                                params![post_id],
                            )?;
                            if let Some(view) = load_comment(conn, None, target_id)? {
                                Store::enqueue_event(conn, "public", &LiveEvent::CommentCreated(view))?;
                            }
                        }
                    }
                }
            }
            ("approve_content", "post") => {
                let changed = conn.execute(
                    "UPDATE posts SET state = 'removed', public_reason = 'Removed by a moderator.', updated_at = ?1
                     WHERE id = ?2 AND state = 'published'",
                    params![now, target_id],
                )?;
                if changed > 0 {
                    Store::enqueue_event(conn, "public", &LiveEvent::PostDeleted { id: target_id.to_string() })?;
                }
            }
            ("approve_content", "comment") => {
                let row: Option<(String, String)> = conn
                    .query_row(
                        "SELECT post_id, state FROM comments WHERE id = ?1",
                        params![target_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                if let Some((post_id, state)) = row {
                    if state == "published" {
                        conn.execute(
                            "UPDATE comments SET state = 'removed', public_reason = 'Removed by a moderator.', updated_at = ?1 WHERE id = ?2",
                            params![now, target_id],
                        )?;
                        conn.execute(
                            "UPDATE posts SET comment_count = MAX(comment_count - 1, 0),
                                    score = reaction_like + reaction_helpful * 2 + MAX(comment_count - 1, 0) WHERE id = ?1",
                            params![post_id],
                        )?;
                        Store::enqueue_event(
                            conn,
                            "public",
                            &LiveEvent::CommentDeleted { post_id, id: target_id.to_string() },
                        )?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(reversal_id)
}

/// Whether `actor` may decide an appeal, given who filed it and who took the original action.
fn appeal_decidable(
    conn: &Connection,
    actor: &User,
    user_id: &str,
    original_moderator: Option<&str>,
) -> StoreResult<bool> {
    if !actor.role.is_staff() || actor.id == user_id {
        return Ok(false);
    }
    if let Some(original) = original_moderator {
        if original == actor.id {
            return Ok(false);
        }
        if let Some(orig_user) = load_user_by_id(conn, original)? {
            if orig_user.role.is_admin() && !actor.role.is_admin() {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn appeal_from_row(conn: &Connection, r: &Row<'_>, actor: Option<&User>) -> rusqlite::Result<AppealView> {
    let status = appeal_status_from_db(&r.get::<_, String>(5)?);
    let user_id: String = r.get(13)?;
    let original_moderator: Option<String> = r.get(7)?;
    let original_moderator_name: String = r.get(8)?;
    let decided_by_name: Option<String> = r.get(9)?;
    let can_decide = match actor {
        Some(actor) => {
            matches!(status, AppealStatus::Open | AppealStatus::UnderReview)
                && appeal_decidable(conn, actor, &user_id, original_moderator.as_deref()).unwrap_or(false)
        }
        None => false,
    };
    Ok(AppealView {
        id: r.get(0)?,
        username: r.get(1)?,
        action: r.get(2)?,
        reason: r.get(3)?,
        body: r.get(4)?,
        status,
        created_at: r.get(6)?,
        original_moderator: original_moderator_name,
        decided_by: decided_by_name,
        decision: r.get(10)?,
        decided_at: r.get(11)?,
        can_decide,
    })
}

const APPEAL_SELECT: &str = "
SELECT a.id, u.username, ma.action, ma.reason, a.body, a.status, a.created_at,
       ma.moderator_id, ma.moderator_name, d.username, a.decision, a.decided_at, a.explanation,
       a.user_id
FROM appeals a
JOIN users u ON u.id = a.user_id
JOIN moderation_actions ma ON ma.id = a.action_id
LEFT JOIN users d ON d.id = a.decided_by
";

fn load_appeal(conn: &Connection, actor: Option<&User>, id: &str) -> StoreResult<Option<AppealView>> {
    let mut stmt = conn.prepare(&format!("{APPEAL_SELECT} WHERE a.id = ?1"))?;
    let mut rows = stmt.query(params![id])?;
    if let Some(row) = rows.next()? {
        Ok(Some(appeal_from_row(conn, row, actor)?))
    } else {
        Ok(None)
    }
}

fn build_mod_user(conn: &Connection, user: &User) -> StoreResult<ModUser> {
    let post_count = count_user_posts(conn, &user.id)?;
    let report_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM reports WHERE target_author_id = ?1",
        params![user.id],
        |r| r.get(0),
    )?;
    let prior_actions = audit_for_subject(conn, &format!("user:{}", user.id), 8)?;
    Ok(ModUser {
        id: user.id.clone(),
        username: user.username.clone(),
        display_name: user.display_name.clone(),
        created_at: user.created_at,
        trust: user.trust,
        role: user.role,
        status: user.status,
        restriction: user.restriction(),
        prior_actions,
        report_count: report_count as u32,
        post_count,
    })
}

fn evidence_rows(conn: &Connection) -> StoreResult<Vec<EvidenceEntry>> {
    let mut stmt = conn.prepare(
        "SELECT id, target_kind, target_id, sha256, created_at, legal_hold, hold_reason
         FROM safety_evidence ORDER BY created_at DESC, id DESC LIMIT 200",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(EvidenceEntry {
            id: r.get(0)?,
            target_kind: r.get(1)?,
            target_id: r.get(2)?,
            sha256: r.get(3)?,
            created_at: r.get(4)?,
            legal_hold: r.get::<_, i64>(5)? != 0,
            hold_reason: r.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

impl Store {
    // ---- dashboard --------------------------------------------------------------------------

    /// Counts and recent activity for the moderation dashboard. `live_connections` is filled in
    /// by the server; everything else is read from the database.
    pub fn mod_overview(&self, actor: &User) -> StoreResult<ModOverview> {
        require_staff(actor)?;
        let conn = self.conn();
        let now = now_ms();
        let count = |sql: &str, args: &[&dyn rusqlite::ToSql]| -> StoreResult<u32> {
            let n: i64 = conn.query_row(sql, args, |r| r.get(0))?;
            Ok(n as u32)
        };
        let pending_posts = count("SELECT COUNT(*) FROM posts WHERE state = 'pending'", &[])?;
        let pending_comments = count("SELECT COUNT(*) FROM comments WHERE state = 'pending'", &[])?;
        let oldest: Option<i64> = conn.query_row(
            "SELECT MIN(t) FROM (
                SELECT MIN(created_at) AS t FROM posts WHERE state = 'pending'
                UNION ALL SELECT MIN(created_at) FROM comments WHERE state = 'pending'
                UNION ALL SELECT MIN(created_at) FROM reports WHERE status IN ('received','reviewing','escalated')
             )",
            [],
            |r| r.get(0),
        )?;
        let health = Health {
            ok: true,
            version: VERSION.to_string(),
            moderation: true,
            registrations: false,
            time: now,
            uptime_secs: self.started.elapsed().as_secs(),
        };
        Ok(ModOverview {
            open_reports: count(
                "SELECT COUNT(*) FROM reports WHERE status IN ('received','reviewing','escalated')",
                &[],
            )?,
            urgent_reports: count(
                "SELECT COUNT(*) FROM reports WHERE status IN ('received','reviewing','escalated') AND urgent = 1",
                &[],
            )?,
            pending_posts,
            pending_comments,
            blocked_24h: count(
                "SELECT COUNT(*) FROM audit_log WHERE action IN ('auto_block','auto_escalate') AND created_at >= ?1",
                &[&(now - DAY_MS)],
            )?,
            active_restrictions: count(
                "SELECT COUNT(*) FROM users WHERE status IN ('suspended','banned')
                    OR (restriction_action = 'warn' AND restriction_at >= ?1)",
                &[&(now - 30 * DAY_MS)],
            )?,
            open_appeals: count(
                "SELECT COUNT(*) FROM appeals WHERE status IN ('open','under_review')",
                &[],
            )?,
            live_connections: 0,
            oldest_pending_secs: oldest.map_or(0, |t| (now - t).max(0) as u64 / 1000),
            uptime_secs: self.started.elapsed().as_secs(),
            db_bytes: self.db_bytes(),
            recent: recent_audit(&conn, 12)?,
            health,
        })
    }

    /// Posts and comments waiting for a human: pending items first, then refused submissions
    /// whose author may want a reason. Urgent items sort ahead of everything.
    pub fn mod_queue(&self, actor: &User) -> StoreResult<Vec<QueueItem>> {
        require_staff(actor)?;
        let conn = self.conn();
        let mut items: Vec<(i64, i64, QueueItem)> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT p.id, p.author_id, p.created_at, p.title, p.body, p.category, p.state,
                        p.verdict_json, p.urgent, p.attachment_id, up.state, up.width, up.height
                 FROM posts p LEFT JOIN uploads up ON up.id = p.attachment_id
                 WHERE p.state IN ('pending','blocked')
                 ORDER BY p.urgent DESC, p.created_at ASC LIMIT 150",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<i64>>(11)?,
                    r.get::<_, Option<i64>>(12)?,
                ))
            })?;
            let mut raw = Vec::new();
            for row in rows {
                raw.push(row?);
            }
            drop(stmt);
            for (id, author_id, created_at, title, body, category, state, verdict_json, urgent, attachment_id, up_state, up_width, up_height) in raw {
                let Some(author) = load_user_by_id(&conn, &author_id)? else {
                    continue;
                };
                let attachment = match (attachment_id, up_state) {
                    (Some(aid), Some(st)) => Some(Attachment {
                        url: format!("/v1/attachments/{aid}"),
                        id: aid,
                        width: up_width.unwrap_or(0) as u32,
                        height: up_height.unwrap_or(0) as u32,
                        state: state_from_db(&st),
                    }),
                    _ => None,
                };
                let item = QueueItem {
                    id: id.clone(),
                    kind: TargetKind::Post,
                    post_id: id,
                    author: author.author(),
                    created_at,
                    title,
                    body,
                    category: Category::from_slug(&category),
                    state: state_from_db(&state),
                    urgent: urgent != 0,
                    verdict: parse_verdict(&verdict_json),
                    attachment,
                    prior_actions: audit_for_subject(&conn, &format!("user:{author_id}"), 5)?,
                };
                items.push((-urgent, created_at, item));
            }
        }
        {
            let mut stmt = conn.prepare(
                "SELECT c.id, c.post_id, c.author_id, c.created_at, c.body, c.state, c.verdict_json,
                        c.urgent, p.title, p.category
                 FROM comments c JOIN posts p ON p.id = c.post_id
                 WHERE c.state IN ('pending','blocked')
                 ORDER BY c.urgent DESC, c.created_at ASC LIMIT 150",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                ))
            })?;
            let mut raw = Vec::new();
            for row in rows {
                raw.push(row?);
            }
            drop(stmt);
            for (id, post_id, author_id, created_at, body, state, verdict_json, urgent, post_title, category) in raw {
                let Some(author) = load_user_by_id(&conn, &author_id)? else {
                    continue;
                };
                let item = QueueItem {
                    id,
                    kind: TargetKind::Comment,
                    post_id,
                    author: author.author(),
                    created_at,
                    title: format!("Comment on: {}", excerpt(&post_title, 70)),
                    body,
                    category: Category::from_slug(&category),
                    state: state_from_db(&state),
                    urgent: urgent != 0,
                    verdict: parse_verdict(&verdict_json),
                    attachment: None,
                    prior_actions: audit_for_subject(&conn, &format!("user:{author_id}"), 5)?,
                };
                items.push((-urgent, created_at, item));
            }
        }
        items.sort_by_key(|(neg_urgent, created_at, _)| (*neg_urgent, *created_at));
        Ok(items.into_iter().map(|(_, _, item)| item).collect())
    }

    /// A moderator's decision on a queued post or comment: `approve`, `remove`, `block` or
    /// `escalate`. Moderators cannot decide on their own content or on another staff member's.
    pub fn decide_queue_item(
        &self,
        actor: &User,
        kind: TargetKind,
        id: &str,
        action: &str,
        raw_reason: &str,
    ) -> StoreResult<()> {
        require_staff(actor)?;
        if !matches!(kind, TargetKind::Post | TargetKind::Comment) {
            return Err(StoreError::Invalid("Only posts and comments can be queued.".into()));
        }
        if !matches!(action, "approve" | "remove" | "block" | "escalate") {
            return Err(StoreError::Invalid(
                "Choose approve, remove, block or escalate.".into(),
            ));
        }
        let reason = clean_text(raw_reason).map_err(StoreError::Invalid)?;
        if reason.chars().count() > 500 {
            return Err(StoreError::Invalid("Keep the reason under 500 characters.".into()));
        }
        if action != "approve" && reason.chars().count() < 3 {
            return Err(StoreError::Invalid("Give a short reason for this decision.".into()));
        }
        let conn = self.conn();
        let (author_id, state_db, post_id_opt, title, body): (String, String, Option<String>, String, String) =
            match kind {
                TargetKind::Post => {
                    let row: Option<(String, String, String, String)> = conn
                        .query_row(
                            "SELECT author_id, state, title, body FROM posts WHERE id = ?1",
                            params![id],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                        )
                        .optional()?;
                    let Some((author_id, state, title, body)) = row else {
                        return Err(StoreError::NotFound("That post no longer exists.".into()));
                    };
                    (author_id, state, None, title, body)
                }
                _ => {
                    let row: Option<(String, String, String, String, String)> = conn
                        .query_row(
                            "SELECT c.author_id, c.state, c.post_id, p.title, c.body FROM comments c JOIN posts p ON p.id = c.post_id WHERE c.id = ?1",
                            params![id],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                        )
                        .optional()?;
                    let Some((author_id, state, post_id, title, body)) = row else {
                        return Err(StoreError::NotFound("That comment no longer exists.".into()));
                    };
                    (author_id, state, Some(post_id), title, body)
                }
            };
        let old_state = state_from_db(&state_db);
        if !matches!(old_state, ContentState::Pending | ContentState::Blocked) {
            return Err(StoreError::Conflict(
                "That item is no longer waiting for review.".into(),
            ));
        }
        staff_may_act_on(&conn, actor, &author_id)?;
        let now = now_ms();
        let kind_str = kind_db(kind);
        let tx = conn.unchecked_transaction()?;
        let author = load_user_by_id(&tx, &author_id)?;
        match action {
            "approve" => {
                if kind == TargetKind::Post {
                    tx.execute(
                        "UPDATE posts SET state = 'published', public_reason = NULL, updated_at = ?1 WHERE id = ?2",
                        params![now, id],
                    )?;
                    let attachment: Option<String> = tx
                        .query_row("SELECT attachment_id FROM posts WHERE id = ?1", params![id], |r| r.get(0))
                        .optional()?
                        .flatten();
                    if let Some(aid) = attachment {
                        tx.execute(
                            "UPDATE uploads SET state = 'approved', reviewed_by = ?1, reviewed_at = ?2 WHERE id = ?3",
                            params![actor.id, now, aid],
                        )?;
                    }
                    if let Some(view) = load_post(&tx, None, id)? {
                        Store::enqueue_event(&tx, "public", &LiveEvent::PostCreated(view))?;
                    }
                } else {
                    tx.execute(
                        "UPDATE comments SET state = 'published', public_reason = NULL, updated_at = ?1 WHERE id = ?2",
                        params![now, id],
                    )?;
                    if let Some(post_id) = &post_id_opt {
                        let post_state: Option<String> = tx
                            .query_row("SELECT state FROM posts WHERE id = ?1", params![post_id], |r| r.get(0))
                            .optional()?;
                        if post_state.as_deref() == Some("published") {
                            tx.execute(
                                "UPDATE posts SET comment_count = comment_count + 1,
                                        score = reaction_like + reaction_helpful * 2 + comment_count + 1 WHERE id = ?1",
                                params![post_id],
                            )?;
                            if let Some(view) = load_comment(&tx, None, id)? {
                                Store::enqueue_event(&tx, "public", &LiveEvent::CommentCreated(view))?;
                            }
                        }
                    }
                }
                let action_id = record_action(
                    &tx,
                    Some(&actor.id),
                    &actor.username,
                    &author_id,
                    Some(kind_str),
                    Some(id),
                    "approve_content",
                    if reason.is_empty() { "approved by a moderator" } else { &reason },
                    None,
                    None,
                )?;
                append_audit(
                    &tx,
                    &actor.id,
                    &actor.username,
                    "content_approved",
                    &content_subject(kind_str, id),
                    if reason.is_empty() { "approved by a moderator" } else { &reason },
                    Some(&action_id),
                )?;
                if let Some(author) = author {
                    let label = if kind == TargetKind::Post { "post" } else { "comment" };
                    notify(
                        &tx,
                        &author.id,
                        NotificationKind::Moderation,
                        format!("Your {label} was approved and is now published. Thank you."),
                        post_id_opt.as_deref().or(Some(id)),
                    )?;
                }
            }
            "remove" | "block" => {
                let (new_state, public_reason, event_action, audit_name, record_name) = if action == "remove" {
                    ("removed", "Removed by a moderator.", "content_removed", "content_removed", "remove_content")
                } else {
                    ("blocked", "Not published after moderator review.", "content_blocked", "content_blocked", "block_content")
                };
                if kind == TargetKind::Post {
                    tx.execute(
                        "UPDATE posts SET state = ?1, public_reason = ?2, updated_at = ?3 WHERE id = ?4",
                        params![new_state, public_reason, now, id],
                    )?;
                    if old_state == ContentState::Published {
                        Store::enqueue_event(&tx, "public", &LiveEvent::PostDeleted { id: id.to_string() })?;
                    }
                } else {
                    tx.execute(
                        "UPDATE comments SET state = ?1, public_reason = ?2, updated_at = ?3 WHERE id = ?4",
                        params![new_state, public_reason, now, id],
                    )?;
                    if old_state == ContentState::Published {
                        if let Some(post_id) = &post_id_opt {
                            tx.execute(
                                "UPDATE posts SET comment_count = MAX(comment_count - 1, 0),
                                        score = reaction_like + reaction_helpful * 2 + MAX(comment_count - 1, 0) WHERE id = ?1",
                                params![post_id],
                            )?;
                            Store::enqueue_event(
                                &tx,
                                "public",
                                &LiveEvent::CommentDeleted { post_id: post_id.clone(), id: id.to_string() },
                            )?;
                        }
                    }
                }
                let action_id = record_action(
                    &tx,
                    Some(&actor.id),
                    &actor.username,
                    &author_id,
                    Some(kind_str),
                    Some(id),
                    record_name,
                    &reason,
                    None,
                    None,
                )?;
                append_audit(
                    &tx,
                    &actor.id,
                    &actor.username,
                    audit_name,
                    &content_subject(kind_str, id),
                    &reason,
                    Some(&action_id),
                )?;
                if let Some(author) = author {
                    let label = if kind == TargetKind::Post { "post" } else { "comment" };
                    notify(
                        &tx,
                        &author.id,
                        NotificationKind::Moderation,
                        format!("A moderator did not publish your {label}: {reason}. You can appeal from Safety."),
                        post_id_opt.as_deref().or(Some(id)),
                    )?;
                }
                let _ = event_action;
            }
            "escalate" => {
                if kind == TargetKind::Post {
                    tx.execute(
                        "UPDATE posts SET state = 'blocked', urgent = 1, evidence_hold = 1,
                                public_reason = 'This post is with the safety team for review.', updated_at = ?1 WHERE id = ?2",
                        params![now, id],
                    )?;
                } else {
                    tx.execute(
                        "UPDATE comments SET state = 'blocked', urgent = 1, evidence_hold = 1,
                                public_reason = 'This comment is with the safety team for review.', updated_at = ?1 WHERE id = ?2",
                        params![now, id],
                    )?;
                }
                let snapshot = serde_json::json!({
                    "kind": kind_str,
                    "id": id,
                    "post_id": post_id_opt,
                    "post_title": title,
                    "author": author.as_ref().map(|a| a.username.clone()),
                    "author_id": author_id,
                    "body": body,
                    "escalated_at": now,
                    "escalated_by": actor.username,
                    "reason": reason,
                });
                hold_evidence(
                    &tx,
                    kind_str,
                    id,
                    snapshot,
                    &format!("escalated by moderator: {}", excerpt(&reason, 80)),
                    &actor.id,
                )?;
                let action_id = record_action(
                    &tx,
                    Some(&actor.id),
                    &actor.username,
                    &author_id,
                    Some(kind_str),
                    Some(id),
                    "escalate_content",
                    &reason,
                    None,
                    None,
                )?;
                append_audit(
                    &tx,
                    &actor.id,
                    &actor.username,
                    "content_escalated",
                    &content_subject(kind_str, id),
                    &reason,
                    Some(&action_id),
                )?;
                if let Some(author) = author {
                    notify(
                        &tx,
                        &author.id,
                        NotificationKind::Moderation,
                        "Your content is with the safety team for review.",
                        post_id_opt.as_deref().or(Some(id)),
                    )?;
                }
                Store::enqueue_event(&tx, "staff", &LiveEvent::ModerationQueue)?;
            }
            _ => unreachable!(),
        }
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(())
    }

    // ---- reports ----------------------------------------------------------------------------

    /// Reports in the staff queue. Open reports (received, reviewing, escalated) come first;
    /// `all` also lists closed ones. Each report carries the target, its surrounding context and
    /// the target author's prior moderation history.
    pub fn mod_reports(&self, actor: &User, all: bool) -> StoreResult<Vec<ModReport>> {
        require_staff(actor)?;
        let conn = self.conn();
        let sql = if all {
            "SELECT r.id FROM reports r ORDER BY r.urgent DESC, r.created_at DESC LIMIT 200"
        } else {
            "SELECT r.id FROM reports r WHERE r.status IN ('received','reviewing','escalated')
             ORDER BY r.urgent DESC, r.created_at ASC LIMIT 200"
        };
        let mut stmt = conn.prepare(sql)?;
        let ids: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut out = Vec::new();
        for id in ids {
            let Some(row) = load_report_row(&conn, &id)? else {
                continue;
            };
            let info = build_target_info(&conn, row.target_kind, &row.target_id)?;
            let author_id = if info.author_id.is_empty() { row.target_author_id.clone() } else { info.author_id };
            let author = load_user_by_id(&conn, &author_id)?;
            let Some(author) = author else {
                continue;
            };
            let assigned_to = match row.assigned_to.as_deref() {
                Some(uid) => username_of(&conn, uid)?,
                None => None,
            };
            out.push(ModReport {
                id: row.id,
                target_kind: row.target_kind,
                target_id: row.target_id.clone(),
                target_excerpt: info.excerpt,
                target_state: info.state,
                target_author: author.author(),
                reporter: row.reporter,
                reason: row.reason,
                details: row.details,
                created_at: row.created_at,
                status: row.status,
                urgent: row.urgent,
                prior_actions: audit_for_subject(&conn, &format!("user:{}", author.id), 6)?,
                context: info.context,
                assigned_to,
            });
        }
        Ok(out)
    }

    /// Claims a report for review: marks it `reviewing` and assigns it to the caller. A report
    /// already assigned to another moderator cannot be claimed.
    pub fn claim_report(&self, actor: &User, id: &str) -> StoreResult<()> {
        require_staff(actor)?;
        let conn = self.conn();
        let row = load_report_row(&conn, id)?
            .ok_or_else(|| StoreError::NotFound("That report does not exist.".into()))?;
        if !matches!(row.status, ReportStatus::Received | ReportStatus::Reviewing | ReportStatus::Escalated) {
            return Err(StoreError::Conflict("That report is already closed.".into()));
        }
        if let Some(assigned) = row.assigned_to.as_deref() {
            if assigned != actor.id {
                return Err(StoreError::Conflict(
                    "Another moderator has already claimed this report.".into(),
                ));
            }
        }
        let tx = conn.unchecked_transaction()?;
        let new_status = if row.status == ReportStatus::Escalated {
            ReportStatus::Escalated
        } else {
            ReportStatus::Reviewing
        };
        tx.execute(
            "UPDATE reports SET status = ?1, assigned_to = ?2, updated_at = ?3 WHERE id = ?4",
            params![report_status_to_db(new_status), actor.id, now_ms(), id],
        )?;
        append_audit(
            &tx,
            &actor.id,
            &actor.username,
            "report_claimed",
            &format!("report:{id}"),
            "claimed for review",
            None,
        )?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(())
    }

    /// Resolves a report. The action decides what happens to the target and its author:
    /// `dismiss`, `approve`, `remove`, `warn`, `suspend` (with hours), `ban` or `escalate`.
    /// The reporter only ever sees the report's new status and a generic resolution.
    pub fn resolve_report(&self, actor: &User, id: &str, resolve: ResolveReport) -> StoreResult<ReportAck> {
        require_staff(actor)?;
        let action = resolve.action.as_str();
        if !matches!(action, "dismiss" | "approve" | "remove" | "warn" | "suspend" | "ban" | "escalate") {
            return Err(StoreError::Invalid("Choose a valid report action.".into()));
        }
        let reason = clean_text(&resolve.reason).map_err(StoreError::Invalid)?;
        if reason.chars().count() > 500 {
            return Err(StoreError::Invalid("Keep the reason under 500 characters.".into()));
        }
        if !matches!(action, "dismiss" | "approve") && reason.chars().count() < 3 {
            return Err(StoreError::Invalid("Give a short reason for this action.".into()));
        }
        let conn = self.conn();
        let report = load_report_row(&conn, id)?
            .ok_or_else(|| StoreError::NotFound("That report does not exist.".into()))?;
        if !matches!(report.status, ReportStatus::Received | ReportStatus::Reviewing | ReportStatus::Escalated) {
            return Err(StoreError::Conflict("That report is already closed.".into()));
        }
        if report.target_author_id == actor.id {
            return Err(StoreError::Forbidden(
                "You cannot resolve a report about your own content.".into(),
            ));
        }
        if !matches!(action, "dismiss" | "approve") {
            staff_may_act_on(&conn, actor, &report.target_author_id)?;
        }
        if matches!(action, "approve" | "remove") && report.target_kind == TargetKind::Profile {
            return Err(StoreError::Invalid(
                "Profiles cannot be approved or removed. Warn, suspend, ban, escalate or dismiss instead."
                    .into(),
            ));
        }
        if action == "suspend" && resolve.hours.is_none_or(|h| !(1..=720).contains(&h)) {
            return Err(StoreError::Invalid(
                "Choose a suspension between 1 and 720 hours.".into(),
            ));
        }
        let now = now_ms();
        let kind_str = kind_db(report.target_kind);
        let tx = conn.unchecked_transaction()?;
        let target_author = load_user_by_id(&tx, &report.target_author_id)?
            .ok_or_else(|| StoreError::NotFound("The reported account no longer exists.".into()))?;
        let (new_status, public_resolution, ack_message) = match action {
            "dismiss" => (
                ReportStatus::Dismissed,
                "A moderator reviewed this report and found no rule was broken.",
                "A moderator reviewed this report and found no rule was broken.",
            ),
            "approve" => {
                match report.target_kind {
                    TargetKind::Post => {
                        let state: Option<String> = tx
                            .query_row("SELECT state FROM posts WHERE id = ?1", params![report.target_id], |r| r.get(0))
                            .optional()?;
                        if let Some(state) = state {
                            if state != "published" {
                                tx.execute(
                                    "UPDATE posts SET state = 'published', public_reason = NULL, updated_at = ?1 WHERE id = ?2",
                                    params![now, report.target_id],
                                )?;
                                let attachment: Option<String> = tx
                                    .query_row("SELECT attachment_id FROM posts WHERE id = ?1", params![report.target_id], |r| r.get(0))
                                    .optional()?
                                    .flatten();
                                if let Some(aid) = attachment {
                                    tx.execute(
                                        "UPDATE uploads SET state = 'approved', reviewed_by = ?1, reviewed_at = ?2 WHERE id = ?3",
                                        params![actor.id, now, aid],
                                    )?;
                                }
                                if let Some(view) = load_post(&tx, None, &report.target_id)? {
                                    Store::enqueue_event(&tx, "public", &LiveEvent::PostCreated(view))?;
                                }
                            }
                        }
                    }
                    TargetKind::Comment => {
                        let row: Option<(String, String)> = tx
                            .query_row(
                                "SELECT post_id, state FROM comments WHERE id = ?1",
                                params![report.target_id],
                                |r| Ok((r.get(0)?, r.get(1)?)),
                            )
                            .optional()?;
                        if let Some((post_id, state)) = row {
                            if state != "published" {
                                tx.execute(
                                    "UPDATE comments SET state = 'published', public_reason = NULL, updated_at = ?1 WHERE id = ?2",
                                    params![now, report.target_id],
                                )?;
                                let post_state: Option<String> = tx
                                    .query_row("SELECT state FROM posts WHERE id = ?1", params![post_id], |r| r.get(0))
                                    .optional()?;
                                if post_state.as_deref() == Some("published") {
                                    tx.execute(
                                        "UPDATE posts SET comment_count = comment_count + 1,
                                                score = reaction_like + reaction_helpful * 2 + comment_count + 1 WHERE id = ?1",
                                        params![post_id],
                                    )?;
                                    if let Some(view) = load_comment(&tx, None, &report.target_id)? {
                                        Store::enqueue_event(&tx, "public", &LiveEvent::CommentCreated(view))?;
                                    }
                                }
                            }
                        }
                    }
                    TargetKind::Profile => {}
                }
                let action_id = record_action(
                    &tx,
                    Some(&actor.id),
                    &actor.username,
                    &report.target_author_id,
                    Some(kind_str),
                    Some(&report.target_id),
                    "approve_content",
                    if reason.is_empty() { "content approved" } else { &reason },
                    None,
                    Some(&report.id),
                )?;
                append_audit(
                    &tx,
                    &actor.id,
                    &actor.username,
                    "content_approved",
                    &content_subject(kind_str, &report.target_id),
                    if reason.is_empty() { "approved via report review" } else { &reason },
                    Some(&action_id),
                )?;
                if matches!(report.target_kind, TargetKind::Post | TargetKind::Comment) {
                    notify(
                        &tx,
                        &report.target_author_id,
                        NotificationKind::Moderation,
                        "Your content was approved and is now published. Thank you.",
                        Some(&report.target_id),
                    )?;
                }
                (
                    ReportStatus::Resolved,
                    "A moderator reviewed this report and the content stays up.",
                    "A moderator reviewed this report and the content stays up.",
                )
            }
            "remove" => {
                if report.target_kind == TargetKind::Post {
                    let state: Option<String> = tx
                        .query_row("SELECT state FROM posts WHERE id = ?1", params![report.target_id], |r| r.get(0))
                        .optional()?;
                    tx.execute(
                        "UPDATE posts SET state = 'removed', public_reason = 'Removed by a moderator.', updated_at = ?1 WHERE id = ?2",
                        params![now, report.target_id],
                    )?;
                    if state.as_deref() == Some("published") {
                        Store::enqueue_event(&tx, "public", &LiveEvent::PostDeleted { id: report.target_id.clone() })?;
                    }
                } else {
                    let row: Option<(String, String)> = tx
                        .query_row(
                            "SELECT post_id, state FROM comments WHERE id = ?1",
                            params![report.target_id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?;
                    tx.execute(
                        "UPDATE comments SET state = 'removed', public_reason = 'Removed by a moderator.', updated_at = ?1 WHERE id = ?2",
                        params![now, report.target_id],
                    )?;
                    if let Some((post_id, state)) = row {
                        if state == "published" {
                            tx.execute(
                                "UPDATE posts SET comment_count = MAX(comment_count - 1, 0),
                                        score = reaction_like + reaction_helpful * 2 + MAX(comment_count - 1, 0) WHERE id = ?1",
                                params![post_id],
                            )?;
                            Store::enqueue_event(
                                &tx,
                                "public",
                                &LiveEvent::CommentDeleted { post_id, id: report.target_id.clone() },
                            )?;
                        }
                    }
                }
                let action_id = record_action(
                    &tx,
                    Some(&actor.id),
                    &actor.username,
                    &report.target_author_id,
                    Some(kind_str),
                    Some(&report.target_id),
                    "remove_content",
                    &reason,
                    None,
                    Some(&report.id),
                )?;
                append_audit(
                    &tx,
                    &actor.id,
                    &actor.username,
                    "content_removed",
                    &content_subject(kind_str, &report.target_id),
                    &reason,
                    Some(&action_id),
                )?;
                notify(
                    &tx,
                    &report.target_author_id,
                    NotificationKind::Moderation,
                    format!("A moderator removed your content: {reason}. You can appeal from Safety."),
                    Some(&report.target_id),
                )?;
                (
                    ReportStatus::Resolved,
                    "A moderator reviewed this report and action was taken.",
                    "Thank you. A moderator reviewed this report and took action.",
                )
            }
            "warn" | "suspend" | "ban" => {
                apply_account_action(
                    &tx,
                    actor,
                    &target_author,
                    action,
                    &reason,
                    resolve.hours,
                    Some(kind_str),
                    Some(&report.target_id),
                    Some(&report.id),
                )?;
                (
                    ReportStatus::Resolved,
                    "A moderator reviewed this report and action was taken.",
                    "Thank you. A moderator reviewed this report and took action.",
                )
            }
            "escalate" => {
                let info = build_target_info(&tx, report.target_kind, &report.target_id)?;
                let snapshot = serde_json::json!({
                    "report_id": report.id,
                    "target_kind": kind_str,
                    "target_id": report.target_id,
                    "reason_category": report.reason.slug(),
                    "details": report.details,
                    "reporter": report.reporter,
                    "reported_author": report.target_author_id,
                    "target_excerpt": info.excerpt,
                    "context": info.context.iter().map(|c| serde_json::json!({
                        "label": c.label, "author": c.author, "body": c.body, "created_at": c.created_at,
                    })).collect::<Vec<_>>(),
                    "escalated_at": now,
                    "escalated_by": actor.username,
                    "note": reason,
                });
                hold_evidence(
                    &tx,
                    kind_str,
                    &report.target_id,
                    snapshot,
                    &format!("report {} escalated: {}", report.id, excerpt(&reason, 80)),
                    &actor.id,
                )?;
                let action_id = record_action(
                    &tx,
                    Some(&actor.id),
                    &actor.username,
                    &report.target_author_id,
                    Some(kind_str),
                    Some(&report.target_id),
                    "escalate_content",
                    &reason,
                    None,
                    Some(&report.id),
                )?;
                append_audit(
                    &tx,
                    &actor.id,
                    &actor.username,
                    "report_escalated",
                    &format!("report:{}", report.id),
                    &reason,
                    Some(&action_id),
                )?;
                Store::enqueue_event(&tx, "staff", &LiveEvent::ModerationQueue)?;
                (
                    ReportStatus::Escalated,
                    "This report was escalated for a safety review.",
                    "What you reported was escalated for a safety review. Thank you.",
                )
            }
            _ => unreachable!(),
        };
        if action == "dismiss" {
            let action_id = record_action(
                &tx,
                Some(&actor.id),
                &actor.username,
                &report.target_author_id,
                Some(kind_str),
                Some(&report.target_id),
                "dismiss_report",
                if reason.is_empty() { "no rule broken" } else { &reason },
                None,
                Some(&report.id),
            )?;
            append_audit(
                &tx,
                &actor.id,
                &actor.username,
                "report_dismissed",
                &format!("report:{}", report.id),
                if reason.is_empty() { "no rule broken" } else { &reason },
                Some(&action_id),
            )?;
        }
        let urgent = report.urgent || action == "escalate";
        tx.execute(
            "UPDATE reports SET status = ?1, updated_at = ?2, resolver_id = ?3,
                    assigned_to = COALESCE(assigned_to, ?3), resolution = ?4, public_resolution = ?5,
                    urgent = ?6
             WHERE id = ?7",
            params![
                report_status_to_db(new_status),
                now,
                actor.id,
                format!("{action}: {reason}"),
                public_resolution,
                i64::from(urgent),
                report.id
            ],
        )?;
        append_audit(
            &tx,
            &actor.id,
            &actor.username,
            "report_resolved",
            &format!("report:{}", report.id),
            &format!("{action} ({})", report_status_to_db(new_status)),
            None,
        )?;
        // Tell the reporter what happened, without any confidential detail.
        if report.reporter_id != actor.id {
            notify(
                &tx,
                &report.reporter_id,
                NotificationKind::Moderation,
                ack_message,
                None,
            )?;
        }
        Store::enqueue_event(
            &tx,
            &format!("user:{}", report.reporter_id),
            &LiveEvent::ReportUpdated { id: report.id.clone(), status: new_status },
        )?;
        Store::enqueue_event(
            &tx,
            "staff",
            &LiveEvent::ReportUpdated { id: report.id.clone(), status: new_status },
        )?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(ReportAck {
            id: report.id,
            status: new_status,
            message: ack_message.to_string(),
        })
    }

    // ---- users ------------------------------------------------------------------------------

    /// Searches accounts for the staff user panel. Returns only what moderation needs: name,
    /// creation date, role, trust, status, active restriction, recent actions and report count.
    pub fn mod_users(&self, actor: &User, query: &str) -> StoreResult<Vec<ModUser>> {
        require_staff(actor)?;
        let q = clean_text(query).unwrap_or_default();
        let q = q.chars().take(48).collect::<String>();
        let conn = self.conn();
        let ids: Vec<String> = if q.is_empty() {
            let mut stmt = conn.prepare("SELECT id FROM users ORDER BY created_at DESC LIMIT 50")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            let pattern = format!("%{}%", q.replace('%', "").replace('_', ""));
            let mut stmt = conn.prepare(
                "SELECT id FROM users WHERE username LIKE ?1 OR display_name LIKE ?1 ORDER BY created_at DESC LIMIT 50",
            )?;
            let rows = stmt.query_map(params![pattern], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut out = Vec::new();
        for id in ids {
            if let Some(user) = load_user_by_id(&conn, &id)? {
                out.push(build_mod_user(&conn, &user)?);
            }
        }
        Ok(out)
    }

    /// Takes a moderation action against an account: `warn`, `suspend` (with hours), `ban`,
    /// `restore` (lift a restriction) or `note` (history only). Roles are never changed here.
    pub fn user_action(&self, actor: &User, target_id: &str, action: UserAction) -> StoreResult<ModUser> {
        require_staff(actor)?;
        let verb = action.action.as_str();
        if !matches!(verb, "warn" | "suspend" | "ban" | "restore" | "note") {
            return Err(StoreError::Invalid(
                "Choose warn, suspend, ban, restore or note.".into(),
            ));
        }
        let reason = clean_text(&action.reason).map_err(StoreError::Invalid)?;
        if reason.chars().count() < 3 {
            return Err(StoreError::Invalid("Give a short reason for this action.".into()));
        }
        if reason.chars().count() > 500 {
            return Err(StoreError::Invalid("Keep the reason under 500 characters.".into()));
        }
        let conn = self.conn();
        staff_may_act_on(&conn, actor, target_id)?;
        let target = load_user_by_id(&conn, target_id)?
            .ok_or_else(|| StoreError::NotFound("No account has that id.".into()))?;
        let tx = conn.unchecked_transaction()?;
        apply_account_action(
            &tx,
            actor,
            &target,
            verb,
            &reason,
            action.hours,
            None,
            None,
            None,
        )?;
        let updated = load_user_by_id(&tx, target_id)?
            .ok_or_else(|| StoreError::Internal("target missing".into()))?;
        let mod_user = build_mod_user(&tx, &updated)?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(mod_user)
    }

    /// Reverses one moderation action. Only a different moderator may do this; a warning,
    /// suspension, ban or content removal is lifted when it is still the active one.
    pub fn reverse_action(&self, actor: &User, action_id: &str, raw_reason: &str) -> StoreResult<()> {
        require_staff(actor)?;
        let reason = clean_text(raw_reason).map_err(StoreError::Invalid)?;
        if reason.chars().count() < 3 {
            return Err(StoreError::Invalid("Give a short reason for reversing this action.".into()));
        }
        if reason.chars().count() > 500 {
            return Err(StoreError::Invalid("Keep the reason under 500 characters.".into()));
        }
        let conn = self.conn();
        let original = load_action(&conn, action_id)?
            .ok_or_else(|| StoreError::NotFound("That moderation action does not exist.".into()))?;
        if original.reversed {
            return Err(StoreError::Conflict("That action was already reversed.".into()));
        }
        if original.action == "reverse" {
            return Err(StoreError::Forbidden("A reversal cannot itself be reversed.".into()));
        }
        if original.moderator_id.as_deref() == Some(actor.id.as_str()) {
            return Err(StoreError::Forbidden(
                "Another moderator must review this action.".into(),
            ));
        }
        if let Some(orig_id) = original.moderator_id.as_deref() {
            if let Some(orig_user) = load_user_by_id(&conn, orig_id)? {
                if orig_user.role.is_admin() && !actor.role.is_admin() {
                    return Err(StoreError::Forbidden(
                        "An administrator's action can only be reviewed by another administrator."
                            .into(),
                    ));
                }
            }
        }
        if original.target_user_id == actor.id {
            return Err(StoreError::Forbidden(
                "You cannot reverse an action taken against yourself.".into(),
            ));
        }
        if !matches!(original.action.as_str(), "warn" | "suspend" | "ban" | "remove_content" | "block_content" | "escalate_content" | "approve_content") {
            return Err(StoreError::Invalid(
                "That kind of action is not reversed from here.".into(),
            ));
        }
        let target = load_user_by_id(&conn, &original.target_user_id)?;
        let tx = conn.unchecked_transaction()?;
        reverse_original(&tx, actor, &original, &reason)?;
        if target.is_some() {
            notify(
                &tx,
                &original.target_user_id,
                NotificationKind::Moderation,
                format!("A moderator reversed an earlier action on your account: {reason}."),
                None,
            )?;
        }
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(())
    }

    // ---- appeals ----------------------------------------------------------------------------

    /// Files an appeal against one of the caller's own active moderation actions. One appeal
    /// per action; a later action of a different kind on the same account needs its own appeal.
    pub fn file_appeal(&self, user: &User, draft: AppealDraft) -> StoreResult<AppealView> {
        let body = clean_text(&draft.body).map_err(StoreError::Invalid)?;
        let len = body.chars().count();
        if len < 10 {
            return Err(StoreError::Invalid(
                "Tell the reviewer why this action should be reconsidered (at least 10 characters)."
                    .into(),
            ));
        }
        if len > 1000 {
            return Err(StoreError::Invalid("Keep the appeal under 1000 characters.".into()));
        }
        let conn = self.conn();
        let original = load_action(&conn, &draft.action_id)?
            .ok_or_else(|| StoreError::NotFound("That moderation action does not exist.".into()))?;
        if original.target_user_id != user.id {
            return Err(StoreError::Forbidden(
                "You can only appeal actions taken against your own account.".into(),
            ));
        }
        if original.reversed {
            return Err(StoreError::Conflict("That action was already reversed.".into()));
        }
        if !matches!(
            original.action.as_str(),
            "warn" | "suspend" | "ban" | "remove_content" | "block_content" | "approve_content" | "escalate_content"
        ) {
            return Err(StoreError::Invalid("That action cannot be appealed.".into()));
        }
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM appeals WHERE action_id = ?1",
                params![draft.action_id],
                |r| r.get(0),
            )
            .optional()?;
        if existing.is_some() {
            return Err(StoreError::Conflict("You have already appealed this action.".into()));
        }
        let id = new_id();
        let now = now_ms();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO appeals (id, action_id, user_id, body, status, created_at) VALUES (?1, ?2, ?3, ?4, 'open', ?5)",
            params![id, draft.action_id, user.id, body, now],
        )?;
        append_audit(
            &tx,
            &user.id,
            &user.username,
            "appeal_filed",
            &format!("appeal:{id}"),
            &format!("appeal against {} action", original.action),
            None,
        )?;
        Store::enqueue_event(&tx, "staff", &LiveEvent::ModerationQueue)?;
        Store::enqueue_event(
            &tx,
            &format!("user:{}", user.id),
            &LiveEvent::AppealUpdated { id: id.clone(), status: AppealStatus::Open },
        )?;
        let view = load_appeal(&tx, Some(user), &id)?
            .ok_or_else(|| StoreError::Internal("appeal missing".into()))?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(view)
    }

    /// The caller's own moderation actions and whether each can still be appealed.
    pub fn my_actions(&self, user: &User) -> StoreResult<Vec<MyAction>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT ma.id, ma.action, ma.reason, ma.created_at, ma.expires_at, ma.reversed,
                    (SELECT a.status FROM appeals a WHERE a.action_id = ma.id)
             FROM moderation_actions ma
             WHERE ma.target_user_id = ?1
               AND ma.action IN ('warn','suspend','ban','remove_content','block_content','approve_content','escalate_content')
             ORDER BY ma.created_at DESC LIMIT 100",
        )?;
        let rows = stmt.query_map(params![user.id], |r| {
            let action: String = r.get(1)?;
            let reversed: bool = r.get::<_, i64>(5)? != 0;
            let appeal_status: Option<String> = r.get(6)?;
            let status = appeal_status.map(|s| appeal_status_from_db(&s));
            let can_appeal = !reversed && status.is_none();
            Ok(MyAction {
                id: r.get(0)?,
                action,
                reason: r.get(2)?,
                created_at: r.get(3)?,
                expires_at: r.get(4)?,
                reversed,
                appeal_status: status,
                can_appeal,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Appeals the caller has filed, with their current status and the reviewer's explanation.
    pub fn my_appeals(&self, user: &User) -> StoreResult<Vec<AppealView>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "{APPEAL_SELECT} WHERE a.user_id = ?1 ORDER BY a.created_at DESC LIMIT 100"
        ))?;
        let rows = stmt.query_map(params![user.id], |r| appeal_from_row(&conn, r, Some(user)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Every appeal for the staff queue. `can_decide` is false on the original moderator's own
    /// screen, so the interface never offers a decision the server would refuse.
    pub fn mod_appeals(&self, actor: &User) -> StoreResult<Vec<AppealView>> {
        require_staff(actor)?;
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "{APPEAL_SELECT} ORDER BY CASE a.status WHEN 'open' THEN 0 WHEN 'under_review' THEN 1 ELSE 2 END, a.created_at DESC LIMIT 100"
        ))?;
        let rows = stmt.query_map([], |r| appeal_from_row(&conn, r, Some(actor)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Marks an open appeal as under review. The reviewer must be a different moderator from
    /// the one whose action is being appealed.
    pub fn claim_appeal(&self, actor: &User, id: &str) -> StoreResult<AppealView> {
        require_staff(actor)?;
        let conn = self.conn();
        let row: Option<(String, String, Option<String>)> = conn
            .query_row(
                "SELECT a.status, a.user_id, ma.moderator_id FROM appeals a JOIN moderation_actions ma ON ma.id = a.action_id WHERE a.id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((status_db, user_id, original_moderator)) = row else {
            return Err(StoreError::NotFound("That appeal does not exist.".into()));
        };
        let status = appeal_status_from_db(&status_db);
        if status != AppealStatus::Open {
            return Err(StoreError::Conflict("That appeal is not open for claiming.".into()));
        }
        if !appeal_decidable(&conn, actor, &user_id, original_moderator.as_deref())? {
            return Err(StoreError::Forbidden(
                "A different moderator must review this appeal.".into(),
            ));
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE appeals SET status = 'under_review' WHERE id = ?1 AND status = 'open'",
            params![id],
        )?;
        append_audit(
            &tx,
            &actor.id,
            &actor.username,
            "appeal_claimed",
            &format!("appeal:{id}"),
            "marked under review",
            None,
        )?;
        notify(
            &tx,
            &user_id,
            NotificationKind::Appeal,
            "Your appeal is being reviewed by a moderator.",
            None,
        )?;
        Store::enqueue_event(
            &tx,
            &format!("user:{user_id}"),
            &LiveEvent::AppealUpdated { id: id.to_string(), status: AppealStatus::UnderReview },
        )?;
        Store::enqueue_event(
            &tx,
            "staff",
            &LiveEvent::AppealUpdated { id: id.to_string(), status: AppealStatus::UnderReview },
        )?;
        let view = load_appeal(&tx, Some(actor), id)?
            .ok_or_else(|| StoreError::Internal("appeal missing".into()))?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(view)
    }

    /// Decides an appeal: `uphold` keeps the original action, `overturn` reverses it. The
    /// original moderator can never decide their own action's appeal, and an administrator's
    /// action can only be overturned by another administrator.
    pub fn decide_appeal(&self, actor: &User, id: &str, decision: AppealDecision) -> StoreResult<AppealView> {
        require_staff(actor)?;
        let want_overturn = match decision.decision.as_str() {
            "uphold" | "upheld" => false,
            "overturn" | "overturned" => true,
            _ => return Err(StoreError::Invalid("Choose uphold or overturn.".into())),
        };
        let explanation = clean_text(&decision.explanation).map_err(StoreError::Invalid)?;
        let len = explanation.chars().count();
        if len < 5 {
            return Err(StoreError::Invalid(
                "Explain the decision so the player understands it (at least 5 characters).".into(),
            ));
        }
        if len > 1000 {
            return Err(StoreError::Invalid("Keep the explanation under 1000 characters.".into()));
        }
        let conn = self.conn();
        let row: Option<(String, String, String, Option<String>)> = conn
            .query_row(
                "SELECT a.status, a.user_id, a.action_id, ma.moderator_id
                 FROM appeals a JOIN moderation_actions ma ON ma.id = a.action_id WHERE a.id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((status_db, user_id, action_id, original_moderator)) = row else {
            return Err(StoreError::NotFound("That appeal does not exist.".into()));
        };
        let status = appeal_status_from_db(&status_db);
        if !matches!(status, AppealStatus::Open | AppealStatus::UnderReview) {
            return Err(StoreError::Conflict("That appeal has already been decided.".into()));
        }
        if !appeal_decidable(&conn, actor, &user_id, original_moderator.as_deref())? {
            return Err(StoreError::Forbidden(
                "A different moderator must decide this appeal.".into(),
            ));
        }
        let now = now_ms();
        let tx = conn.unchecked_transaction()?;
        let new_status;
        let decision_text;
        if !want_overturn {
            let decision_note = format!("Upheld: {explanation}");
            tx.execute(
                "UPDATE appeals SET status = 'upheld', decided_by = ?1, decision = ?2,
                        explanation = ?3, decided_at = ?4 WHERE id = ?5",
                params![actor.id, decision_note, explanation, now, id],
            )?;
            append_audit(
                &tx,
                &actor.id,
                &actor.username,
                "appeal_upheld",
                &format!("appeal:{id}"),
                &explanation,
                None,
            )?;
            notify(
                &tx,
                &user_id,
                NotificationKind::Appeal,
                format!("Your appeal was reviewed and the original decision was upheld: {explanation}"),
                None,
            )?;
            new_status = AppealStatus::Upheld;
            decision_text = "upheld".to_string();
        } else {
            let original = load_action(&tx, &action_id)?
                .ok_or_else(|| StoreError::NotFound("The appealed action no longer exists.".into()))?;
            if original.reversed {
                return Err(StoreError::Conflict("That action was already reversed.".into()));
            }
            if original.moderator_id.as_deref() == Some(actor.id.as_str()) {
                return Err(StoreError::Forbidden(
                    "A different moderator must decide this appeal.".into(),
                ));
            }
            let decision_note = format!("Overturned: {explanation}");
            tx.execute(
                "UPDATE appeals SET status = 'overturned', decided_by = ?1, decision = ?2,
                        explanation = ?3, decided_at = ?4 WHERE id = ?5",
                params![actor.id, decision_note, explanation, now, id],
            )?;
            let reversal_id = reverse_original(
                &tx,
                actor,
                &original,
                &format!("appeal {id} overturned: {explanation}"),
            )?;
            append_audit(
                &tx,
                &actor.id,
                &actor.username,
                "appeal_overturned",
                &format!("appeal:{id}"),
                &explanation,
                Some(&reversal_id),
            )?;
            notify(
                &tx,
                &user_id,
                NotificationKind::Appeal,
                format!("Your appeal was successful and the action was reversed: {explanation}"),
                None,
            )?;
            new_status = AppealStatus::Overturned;
            decision_text = "overturned".to_string();
        }
        Store::enqueue_event(
            &tx,
            &format!("user:{user_id}"),
            &LiveEvent::AppealUpdated { id: id.to_string(), status: new_status },
        )?;
        Store::enqueue_event(
            &tx,
            "staff",
            &LiveEvent::AppealUpdated { id: id.to_string(), status: new_status },
        )?;
        let _ = decision_text;
        let view = load_appeal(&tx, Some(actor), id)?
            .ok_or_else(|| StoreError::Internal("appeal missing".into()))?;
        tx.commit()?;
        drop(conn);
        self.wake();
        Ok(view)
    }

    // ---- audit, evidence, roles -------------------------------------------------------------

    /// The most recent audit entries, newest first.
    pub fn audit_log(&self, actor: &User, limit: usize) -> StoreResult<Vec<AuditEntry>> {
        require_staff(actor)?;
        let conn = self.conn();
        recent_audit(&conn, limit.clamp(1, 200))
    }

    /// Recomputes every audit row's hash from its contents and its predecessor. Any edit,
    /// deletion or reordering breaks the chain and is reported at the first bad row.
    pub fn verify_audit(&self, actor: &User) -> StoreResult<AuditVerification> {
        require_admin(actor)?;
        self.verify_audit_chain()
    }

    /// Verifies the audit chain without an actor, for the local operator's command line.
    pub fn verify_audit_chain(&self) -> StoreResult<AuditVerification> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, actor_id, actor_name, action, subject, reason, created_at, prev_hash, hash,
                    COALESCE(action_id, '')
             FROM audit_log ORDER BY seq ASC",
        )?;
        let rows: Vec<(String, String, String, String, String, String, i64, String, String, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut prev = "0".repeat(64);
        let mut count = 0u32;
        for (id, actor_id, actor_name, action, subject, reason, created_at, prev_hash, hash, action_id) in rows {
            count += 1;
            let input = format!(
                "{prev}|{id}|{actor_id}|{actor_name}|{action}|{subject}|{reason}|{created_at}|{action_id}"
            );
            let expected = sha256_hex(input.as_bytes());
            if prev_hash != prev || hash != expected {
                return Ok(AuditVerification {
                    ok: false,
                    rows: count,
                    message: format!(
                        "The audit chain does not match at row {count}. The log may have been altered outside the server."
                    ),
                });
            }
            prev = hash;
        }
        Ok(AuditVerification {
            ok: true,
            rows: count,
            message: format!("{count} audit rows verified; the hash chain is intact."),
        })
    }

    /// Lists held safety evidence without an actor, for the local operator's command line.
    pub fn evidence_list_local(&self) -> StoreResult<Vec<EvidenceEntry>> {
        let conn = self.conn();
        evidence_rows(&conn)
    }

    /// Lists held safety evidence. Administrators only; snapshots are fetched one at a time so
    /// reading them is always an audited event.
    pub fn evidence_list(&self, actor: &User) -> StoreResult<Vec<EvidenceEntry>> {
        require_admin(actor)?;
        let conn = self.conn();
        evidence_rows(&conn)
    }

    /// Reads one held evidence snapshot and records the access in the audit log. The snapshot's
    /// hash is checked against the stored digest; a mismatch is reported as integrity failure.
    pub fn evidence_snapshot(&self, actor: &User, id: &str) -> StoreResult<serde_json::Value> {
        require_admin(actor)?;
        let conn = self.conn();
        let row: Option<(String, String, String, String, String, i64, i64, Option<String>)> = conn
            .query_row(
                "SELECT target_kind, target_id, snapshot, sha256, hold_reason, legal_hold, created_at, created_by
                 FROM safety_evidence WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
            )
            .optional()?;
        let Some((target_kind, target_id, snapshot, sha256, hold_reason, legal_hold, created_at, _created_by)) = row else {
            return Err(StoreError::NotFound("That evidence entry does not exist.".into()));
        };
        let integrity_ok = sha256_hex(snapshot.as_bytes()).eq_ignore_ascii_case(&sha256);
        append_audit(
            &conn,
            &actor.id,
            &actor.username,
            "evidence_viewed",
            &format!("evidence:{id}"),
            &format!("viewed held evidence for {target_kind}:{target_id}"),
            None,
        )?;
        let parsed: serde_json::Value = serde_json::from_str(&snapshot).unwrap_or(serde_json::Value::Null);
        Ok(serde_json::json!({
            "id": id,
            "target_kind": target_kind,
            "target_id": target_id,
            "sha256": sha256,
            "integrity_ok": integrity_ok,
            "legal_hold": legal_hold != 0,
            "hold_reason": hold_reason,
            "created_at": created_at,
            "snapshot": parsed,
        }))
    }

    /// Local-operator export of one evidence entry to a file, for a legal or safety hand-off.
    /// The digest is checked before writing, the file is created owner-only on Unix, and the
    /// export is written to the audit chain. Intended for the server's command line.
    pub fn export_evidence_local(&self, id: &str, path: &std::path::Path) -> StoreResult<EvidenceEntry> {
        let conn = self.conn();
        let row: Option<(String, String, String, String, String, i64, i64, Option<String>)> = conn
            .query_row(
                "SELECT target_kind, target_id, snapshot, sha256, hold_reason, legal_hold, created_at, created_by
                 FROM safety_evidence WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
            )
            .optional()?;
        let Some((target_kind, target_id, snapshot, sha256, hold_reason, legal_hold, created_at, _created_by)) = row else {
            return Err(StoreError::NotFound("That evidence entry does not exist.".into()));
        };
        let integrity_ok = sha256_hex(snapshot.as_bytes()).eq_ignore_ascii_case(&sha256);
        if !integrity_ok {
            return Err(StoreError::Conflict(
                "The evidence snapshot does not match its stored digest; not exporting.".into(),
            ));
        }
        let parsed: serde_json::Value = serde_json::from_str(&snapshot).unwrap_or(serde_json::Value::Null);
        let export = serde_json::json!({
            "id": id,
            "exported_at": now_ms(),
            "target_kind": target_kind,
            "target_id": target_id,
            "sha256": sha256,
            "integrity_ok": integrity_ok,
            "legal_hold": legal_hold != 0,
            "hold_reason": hold_reason,
            "created_at": created_at,
            "snapshot": parsed,
        });
        let text = serde_json::to_string_pretty(&export).map_err(|e| StoreError::Internal(e.to_string()))?;
        fs::write(path, text).map_err(|e| StoreError::Internal(format!("write export: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        append_audit(
            &conn,
            "local",
            "Local operator",
            "evidence_exported",
            &format!("evidence:{id}"),
            &format!("exported held evidence for {target_kind}:{target_id} to an owner-only file"),
            None,
        )?;
        Ok(EvidenceEntry {
            id: id.to_string(),
            target_kind,
            target_id,
            sha256,
            created_at,
            legal_hold: legal_hold != 0,
            hold_reason,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PostDraft, ReportDraft};

    fn setup() -> (tempfile::TempDir, Store, User, User, User, User) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), vec![]).unwrap();
        let admin = store
            .register("rootadmin", "Root Operator", "correct horse battery")
            .unwrap();
        store.grant_role("rootadmin", Role::Administrator).unwrap();
        let admin_user = store.user_for_token(&admin.token).unwrap();
        let mod_a = store
            .register("moda", "Mod A", "correct horse battery")
            .unwrap();
        store.grant_role("moda", Role::Moderator).unwrap();
        let mod_a_user = store.user_for_token(&mod_a.token).unwrap();
        let mod_b = store
            .register("modb", "Mod B", "correct horse battery")
            .unwrap();
        store.grant_role("modb", Role::Moderator).unwrap();
        let mod_b_user = store.user_for_token(&mod_b.token).unwrap();
        let alice = store
            .register("alice", "Alice", "correct horse battery")
            .unwrap();
        let alice_user = store.user_for_token(&alice.token).unwrap();
        (dir, store, admin_user, mod_a_user, mod_b_user, alice_user)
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
    fn members_cannot_reach_moderation_functions() {
        let (_d, store, _admin, _mod_a, _mod_b, alice) = setup();
        assert!(store.mod_overview(&alice).is_err());
        assert!(store.mod_queue(&alice).is_err());
        assert!(store.mod_reports(&alice, false).is_err());
        assert!(store.mod_users(&alice, "").is_err());
        assert!(store.audit_log(&alice, 10).is_err());
        assert!(store.mod_appeals(&alice).is_err());
        assert!(store.evidence_list(&alice).is_err());
    }

    #[test]
    fn queue_approval_publishes_and_holds_images() {
        let (_d, store, _admin, mod_a, _mod_b, alice) = setup();
        let held = store
            .create_post(&alice, draft(Category::Modding, "My mod", "Download at https://example.com/mod"))
            .unwrap();
        assert_eq!(held.state, ContentState::Pending);
        let queue = store.mod_queue(&mod_a).unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].id, held.id);
        store
            .decide_queue_item(&mod_a, TargetKind::Post, &held.id, "approve", "")
            .unwrap();
        let post = store.get_post(None, &held.id).unwrap();
        assert_eq!(post.state, ContentState::Published);
        assert!(store.mod_queue(&mod_a).unwrap().is_empty());
        let audit = store.audit_log(&mod_a, 20).unwrap();
        assert!(audit.iter().any(|a| a.action == "content_approved"));
        // The author was told.
        let notes = store.notifications(&alice).unwrap();
        assert!(notes.iter().any(|n| n.text.contains("approved")));
    }

    #[test]
    fn own_content_and_peer_staff_are_off_limits() {
        let (_d, store, admin, mod_a, mod_b, _alice) = setup();
        // A moderator's own held post cannot be approved by themselves.
        let own = store
            .create_post(&mod_a, draft(Category::Modding, "Mod post", "free onlyfans nudes right here"))
            .unwrap();
        assert_eq!(own.state, ContentState::Blocked);
        assert!(store
            .decide_queue_item(&mod_a, TargetKind::Post, &own.id, "approve", "")
            .is_err());
        assert!(store
            .decide_queue_item(&mod_b, TargetKind::Post, &own.id, "approve", "")
            .is_err());
        // An administrator can decide it, or the original moderator after another moderator
        // cannot; admin is a different person.
        store
            .decide_queue_item(&admin, TargetKind::Post, &own.id, "approve", "")
            .unwrap();
        // A moderator cannot warn another moderator.
        assert!(store
            .user_action(&mod_a, &mod_b.id, UserAction { user_id: mod_b.id.clone(), action: "warn".into(), reason: "test reason".into(), hours: None })
            .is_err());
        // Nor an administrator.
        assert!(store
            .user_action(&mod_a, &admin.id, UserAction { user_id: admin.id.clone(), action: "ban".into(), reason: "test reason".into(), hours: None })
            .is_err());
    }

    #[test]
    fn report_resolution_restricts_account_and_tells_reporter_little() {
        let (_d, store, _admin, mod_a, _mod_b, alice) = setup();
        store
            .register("bob", "Bob", "correct horse battery")
            .unwrap();
        let bob = store.login("bob", "correct horse battery").unwrap();
        let bob_user = store.user_for_token(&bob.token).unwrap();
        let post = store
            .create_post(&bob_user, draft(Category::Discussions, "A post", "some ordinary text here"))
            .unwrap();
        let ack = store
            .file_report(&alice, ReportDraft { target_kind: TargetKind::Post, target_id: post.id.clone(), reason: ReportReason::Harassment, details: "mean".into() })
            .unwrap();
        let reports = store.mod_reports(&mod_a, false).unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].context.len(), 1);
        assert_eq!(reports[0].reporter, "alice");
        store.claim_report(&mod_a, &ack.id).unwrap();
        let ack = store
            .resolve_report(&mod_a, &ack.id, ResolveReport { action: "suspend".into(), reason: "repeated harassment".into(), hours: Some(24) })
            .unwrap();
        assert_eq!(ack.status, ReportStatus::Resolved);
        assert_eq!(ack.message, "Thank you. A moderator reviewed this report and took action.");
        let bob_after = store.user_for_token(&bob.token).unwrap();
        assert_eq!(bob_after.status, AccountStatus::Suspended);
        // A suspended account cannot post or comment, but can read and appeal.
        assert!(store
            .create_post(&bob_after, draft(Category::Discussions, "Another", "trying to post while suspended"))
            .is_err());
        assert!(store.feed(Some(&bob_after), &FeedQuery::default()).is_ok());
        let mine = store.my_reports(&alice).unwrap();
        assert_eq!(mine[0].status, ReportStatus::Resolved);
        assert!(!mine[0].public_resolution.contains("harassment"));
        let notices = store.notifications(&alice).unwrap();
        assert!(notices.iter().any(|n| n.text.contains("took action")));
        // The removed report is closed; a second resolve conflicts.
        assert!(store
            .resolve_report(&mod_a, &ack.id, ResolveReport { action: "dismiss".into(), reason: String::new(), hours: None })
            .is_err());
    }

    #[test]
    fn report_remove_action_reverses_and_appeals_need_another_moderator() {
        let (_d, store, admin, mod_a, mod_b, alice) = setup();
        store.register("bob", "Bob", "correct horse battery").unwrap();
        let bob = store.login("bob", "correct horse battery").unwrap();
        let bob_user = store.user_for_token(&bob.token).unwrap();
        let post = store
            .create_post(&bob_user, draft(Category::Discussions, "A post", "some ordinary text here"))
            .unwrap();
        let ack = store
            .file_report(&alice, ReportDraft { target_kind: TargetKind::Post, target_id: post.id.clone(), reason: ReportReason::Spam, details: String::new() })
            .unwrap();
        store
            .resolve_report(&mod_a, &ack.id, ResolveReport { action: "remove".into(), reason: "off topic advertising".into(), hours: None })
            .unwrap();
        assert!(store.get_post(None, &post.id).is_err());
        // Bob sees the action and can appeal it.
        let actions = store.my_actions(&bob_user).unwrap();
        assert_eq!(actions.len(), 1);
        assert!(actions[0].can_appeal);
        let appeal = store
            .file_appeal(&bob_user, AppealDraft { action_id: actions[0].id.clone(), body: "This was not advertising, it was a guide.".into() })
            .unwrap();
        assert_eq!(appeal.status, AppealStatus::Open);
        // One appeal per action.
        assert!(store
            .file_appeal(&bob_user, AppealDraft { action_id: actions[0].id.clone(), body: "Please look again at this decision.".into() })
            .is_err());
        // The original moderator cannot decide the appeal.
        let for_mod_a = store.mod_appeals(&mod_a).unwrap();
        assert_eq!(for_mod_a.len(), 1);
        assert!(!for_mod_a[0].can_decide);
        assert!(store
            .decide_appeal(&mod_a, &appeal.id, AppealDecision { decision: "overturn".into(), explanation: "I changed my mind.".into() })
            .is_err());
        assert!(store
            .claim_appeal(&mod_a, &appeal.id)
            .is_err());
        // A different moderator can, and overturning restores the post and records the reason.
        let for_mod_b = store.mod_appeals(&mod_b).unwrap();
        assert!(for_mod_b[0].can_decide);
        store.claim_appeal(&mod_b, &appeal.id).unwrap();
        let decided = store
            .decide_appeal(&mod_b, &appeal.id, AppealDecision { decision: "overturn".into(), explanation: "It was a helpful guide, not spam.".into() })
            .unwrap();
        assert_eq!(decided.status, AppealStatus::Overturned);
        assert_eq!(decided.decided_by.as_deref(), Some("modb"));
        assert!(store.get_post(None, &post.id).is_ok());
        let mine = store.my_appeals(&bob_user).unwrap();
        assert_eq!(mine[0].status, AppealStatus::Overturned);
        assert!(mine[0].decision.as_deref().unwrap().contains("helpful guide"));
        // The admin can verify the audit chain and it stays intact after all of this.
        let verified = store.verify_audit(&admin).unwrap();
        assert!(verified.ok, "{}", verified.message);
        assert!(verified.rows > 5);
        // A moderator cannot verify as admin.
        assert!(store.verify_audit(&mod_b).is_err());
        // Audit rows cannot be edited or deleted even directly.
        let conn = store.conn();
        assert!(conn.execute("UPDATE audit_log SET reason = 'x'", []).is_err());
        assert!(conn.execute("DELETE FROM audit_log", []).is_err());
    }

    #[test]
    fn urgent_reports_create_evidence_for_admins_only() {
        let (_d, store, admin, mod_a, _mod_b, _alice) = setup();
        store.register("bob", "Bob", "correct horse battery").unwrap();
        let bob = store.login("bob", "correct horse battery").unwrap();
        let bob_user = store.user_for_token(&bob.token).unwrap();
        let held = store
            .create_post(&bob_user, draft(Category::Discussions, "hello there", "im 14 and horny, dm me on snapchat"))
            .unwrap();
        assert_eq!(held.state, ContentState::Blocked);
        let evidence = store.evidence_list(&admin).unwrap();
        assert_eq!(evidence.len(), 1);
        assert!(evidence[0].legal_hold);
        // Moderators cannot open the evidence vault.
        assert!(store.evidence_list(&mod_a).is_err());
        assert!(store.evidence_snapshot(&mod_a, &evidence[0].id).is_err());
        let snapshot = store.evidence_snapshot(&admin, &evidence[0].id).unwrap();
        assert_eq!(snapshot["integrity_ok"], true);
        assert!(snapshot["snapshot"]["body"].as_str().unwrap().contains("dm me"));
        // Each read is audited.
        let audit = store.audit_log(&admin, 50).unwrap();
        assert!(audit.iter().any(|a| a.action == "evidence_viewed"));
        // Automated moderation never banned the account.
        let bob_after = store.user_for_token(&bob.token).unwrap();
        assert_eq!(bob_after.status, AccountStatus::Active);
    }

    #[test]
    fn warnings_suspensions_and_bans_lift_only_when_active() {
        let (_d, store, _admin, mod_a, mod_b, alice) = setup();
        let warn = store
            .user_action(&mod_a, &alice.id, UserAction { user_id: alice.id.clone(), action: "warn".into(), reason: "rude comment".into(), hours: None })
            .unwrap();
        assert_eq!(warn.restriction.as_ref().unwrap().action, AccountRestriction::Warn);
        assert_eq!(warn.status, AccountStatus::Active);
        // The warned account can still post.
        let post = store
            .create_post(&alice, draft(Category::Discussions, "Still here", "a normal post after a warning"))
            .unwrap();
        assert_eq!(post.state, ContentState::Published);
        let suspension = store
            .user_action(&mod_a, &alice.id, UserAction { user_id: alice.id.clone(), action: "suspend".into(), reason: "second problem".into(), hours: Some(12) })
            .unwrap();
        assert_eq!(suspension.status, AccountStatus::Suspended);
        // A moderator cannot reverse their own action.
        let actions = store.my_actions(&alice).unwrap();
        let suspend_id = actions.iter().find(|a| a.action == "suspend").unwrap().id.clone();
        assert!(store.reverse_action(&mod_a, &suspend_id, "changed my mind").is_err());
        // A different moderator can.
        store.reverse_action(&mod_b, &suspend_id, "warning is enough").unwrap();
        let alice_after = store.user_for_token(&store.login("alice", "correct horse battery").unwrap().token).unwrap();
        assert_eq!(alice_after.status, AccountStatus::Active);
        let actions = store.my_actions(&alice_after).unwrap();
        assert!(actions.iter().find(|a| a.action == "suspend").unwrap().reversed);
        // The audit log has both entries and the chain still verifies.
        let audit = store.audit_log(&mod_a, 100).unwrap();
        assert!(audit.iter().any(|a| a.action == "action_reversed"));
        let admin = store.login("rootadmin", "correct horse battery").unwrap();
        let admin_user = store.user_for_token(&admin.token).unwrap();
        assert!(store.verify_audit(&admin_user).unwrap().ok);
    }

    #[test]
    fn overview_counts_are_real() {
        let (_d, store, _admin, mod_a, _mod_b, alice) = setup();
        let _ = &alice;
        let before = store.mod_overview(&mod_a).unwrap();
        assert_eq!(before.open_reports, 0);
        assert_eq!(before.pending_posts, 0);
        store
            .create_post(&alice, draft(Category::Modding, "Held post", "https://example.com/thing"))
            .unwrap();
        let held = store
            .create_post(&alice, draft(Category::Discussions, "bad", "free onlyfans nudes here"))
            .unwrap();
        let _ = held;
        store
            .create_post(&alice, draft(Category::Discussions, "Clean post", "a perfectly ordinary post"))
            .unwrap();
        let overview = store.mod_overview(&mod_a).unwrap();
        assert_eq!(overview.pending_posts, 1);
        assert_eq!(overview.blocked_24h, 1);
        assert!(overview.oldest_pending_secs <= 5);
        assert!(!overview.recent.is_empty());
        let queue = store.mod_queue(&mod_a).unwrap();
        assert_eq!(queue.len(), 2, "one pending and one blocked");
    }
}
