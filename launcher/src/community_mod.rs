//! The Community moderation dashboard: counts and the first items of each section.
//! The state and handlers live in `community.rs`; the screens only show what the
//! configured server sent.

use super::*;
use dusk_community::*;

impl Launcher {
    pub(crate) fn community_mod(&mut self, cx: &mut Context<Self>) -> Div {
        if !self.community.staff() {
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(18.))
                .w_full()
                .child("Moderation tools need a staff account.".to_string());
        }
        let mut body = div().flex().flex_col().gap(px(8.));
        if let Some(ov) = &self.community.mod_overview {
            let rows: Vec<(&'static str, String)> = vec![
                ("Open reports", ov.open_reports.to_string()),
                ("Urgent reports", ov.urgent_reports.to_string()),
                ("Posts held for review", ov.pending_posts.to_string()),
                ("Comments held for review", ov.pending_comments.to_string()),
                ("Blocked in the last 24h", ov.blocked_24h.to_string()),
                ("Active restrictions", ov.active_restrictions.to_string()),
                ("Open appeals", ov.open_appeals.to_string()),
                ("Live connections", ov.live_connections.to_string()),
            ];
            for (label, count) in rows {
                body = body.child(div().flex().justify_between().child(label.to_string()).child(count));
            }
        }
        if let Some(item) = self.community.mod_queue.first() {
            body = body.child(div().flex().flex_col().gap(px(4.)).child(format!("Queue: {}", item.title)).child(item.author.username.clone()));
        }
        if let Some(r) = self.community.mod_reports.first() {
            body = body.child(div().flex().flex_col().gap(px(4.)).child(format!("Report: {}", r.target_excerpt)).child(r.reason.label().to_string()));
        }
        if let Some(u) = self.community.mod_users.first() {
            body = body.child(div().flex().flex_col().gap(px(4.)).child(format!("User: {} @{}", u.display_name, u.username)).child(u.status.label().to_string()));
        }
        if let Some(a) = self.community.mod_appeals.first() {
            body = body.child(div().flex().flex_col().gap(px(4.)).child(format!("Appeal: {} — {}", a.action, a.status.label())));
        }
        if let Some(e) = self.community.mod_evidence.first() {
            body = body.child(div().flex().flex_col().gap(px(4.)).child(format!("Evidence: {}", e.target_kind)));
        }
        if let Some(a) = self.community.mod_audit.first() {
            body = body.child(div().flex().flex_col().gap(px(4.)).child(format!("Audit: {}", a.action)).child(a.subject.clone()));
        }
        body
    }
}
