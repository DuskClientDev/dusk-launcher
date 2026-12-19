//! The Community page in the launcher UI: server setup, sign-in, feed, post detail,
//! composer, notifications, safety and the report overlay. The state and handlers live in
//! `community.rs`; the client is in `community_client.rs`. Nothing here invents content or
//! moderation results: screens show only what the configured server answered.

use super::*;
use crate::community::{AreaField, Field, NoticeTone, RelationOp, Tab};
use crate::community_text::{self, TextArea};
use crate::line_edit::{self, LineEdit};
use crate::glass_ui as ui;
use crate::glass_ui::white;
use dusk_community::*;
use dusk_theme::glass::{fill, ink, radius};

pub(crate) fn when(ms: i64) -> String {
    if ms <= 0 { return "an unknown time".into(); }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0);
    let diff = (now - ms).max(0) / 1000;
    if diff < 45 { return "just now".into(); }
    if diff < 60 { return "1 min ago".into(); }
    if diff < 3600 { return format!("{} min ago", diff / 60); }
    if diff < 86400 { return format!("{} h ago", diff / 3600); }
    if diff < 7 * 86400 { return format!("{} d ago", diff / 86400); }
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
fn truncate_excerpt(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in text.chars().enumerate() {
        if i >= max { break; }
        out.push(ch);
    }
    if out.chars().count() < text.chars().count() { out.push('…'); }
    out
}
fn human_action(action: &str) -> String { action.replace('_', " ") }

pub(crate) fn c_text(t: &Theme, size: f32, weight: FontWeight, alpha: f32, label: impl Into<SharedString>) -> Div {
    let label = label.into();
    div()
        .font_family(theme::FONT)
        .text_size(px(size))
        .line_height(px((size * 1.4).round()))
        .font_weight(weight)
        .text_color(t.ink.opacity(alpha))
        .child(label)
}
pub(crate) fn banner(t: &Theme, _tone: NoticeTone, message: impl Into<String>) -> Div {
    let message: String = message.into();
    div()
        .flex().items_start().gap(px(10.)).w_full().min_w_0()
        .px(px(14.)).py(px(10.)).rounded(px(radius::ROW))
        .bg(ui::white(0.05)).border_1().border_color(ui::white(crate::glass_ui::edge::REST))
        .child(c_text(t, 13., FontWeight::NORMAL, ink::FULL, message))
}
fn field_block(t: &Theme, label: impl Into<SharedString>, field: Stateful<Div>) -> Div {
    div().flex().flex_col().gap(px(6.)).child(c_text(t, 12.5, FontWeight::MEDIUM, ink::MUTED, label)).child(field)
}
fn chip(t: &Theme, label: impl Into<SharedString>) -> Div {
    div().flex().flex_none().items_center().h(px(22.)).px(px(8.)).rounded(px(radius::SMALL))
        .bg(ui::white(0.06)).border_1().border_color(ui::white(crate::glass_ui::edge::REST))
        .child(c_text(t, 11.5, FontWeight::MEDIUM, ink::BODY, label))
}

impl Launcher {
    fn c_focus(&mut self, f: Field, cx: &mut Context<Self>) -> FocusHandle {
        self.community.focus.entry(f).or_insert_with(|| cx.focus_handle().tab_index(0).tab_stop(true)).clone()
    }
    fn c_focus_area(&mut self, f: AreaField, cx: &mut Context<Self>) -> FocusHandle {
        self.community.area_focus.entry(f).or_insert_with(|| cx.focus_handle().tab_index(0).tab_stop(true)).clone()
    }
    fn c_field(&mut self, f: Field, placeholder: &'static str, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme;
        let handle = self.c_focus(f, cx);
        let focused = self.community.focused == Some(f);
        let edit = self.community.texts.entry(f).or_insert_with(|| LineEdit::new(String::new(), f.max(), 48));
        div()
            .id(SharedString::from(format!("community-field-{f:?}")))
            .track_focus(&handle)
            .child(crate::pad_nav::field(&handle))
            .flex().items_center().h(px(36.)).px(px(12.)).w(px(width))
            .rounded(px(radius::ROW)).border_1()
            .border_color(if focused { t.accent } else { t.rule })
            .bg(t.surface).text_size(px(theme::UI.px)).cursor_text()
            .child(line_edit::content(edit, &t, focused, false, f == Field::AuthPassword, placeholder))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if let Some(h) = this.community.focus.get(&f) { window.focus(h, cx); }
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let handled = match this.community.texts.get_mut(&f) {
                    Some(edit) => line_edit::handle(edit, ev, cx),
                    None => return,
                };
                match handled {
                    line_edit::Key::Enter => match f {
                        Field::ServerUrl => this.c_connect_server(),
                        Field::AuthUsername | Field::AuthDisplay | Field::AuthPassword => this.c_auth_submit(),
                        Field::FeedSearch => this.c_search_feed(),
                        _ => {}
                    },
                    line_edit::Key::Escape => window.blur(cx),
                    line_edit::Key::Pass => return,
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }))
    }
    fn c_area(&mut self, f: AreaField, placeholder: &'static str, height: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme;
        let handle = self.c_focus_area(f, cx);
        let focused = self.community.focused_area == Some(f);
        let area = self.community.areas.entry(f).or_insert_with(|| TextArea::new(String::new(), f.max()));
        let content = area.content(&t, focused, placeholder);
        div()
            .id(SharedString::from(format!("community-area-{f:?}")))
            .track_focus(&handle)
            .child(crate::pad_nav::field(&handle))
            .relative().w_full().h(px(height)).p(px(12.))
            .rounded(px(radius::ROW)).bg(t.surface).border_1()
            .border_color(if focused { t.accent } else { t.rule })
            .font_family(theme::FONT).text_size(px(theme::UI.px)).line_height(px(20.)).cursor_text()
            .child(content)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                if let Some(area) = this.community.areas.get_mut(&f) { area.click(ev.position, ev.click_count, ev.modifiers.shift); }
                if let Some(h) = this.community.area_focus.get(&f) { window.focus(h, cx); }
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let handled = match this.community.areas.get_mut(&f) {
                    Some(area) => community_text::handle(area, ev, cx),
                    None => return,
                };
                match handled {
                    line_edit::Key::Escape => window.blur(cx),
                    line_edit::Key::Pass => return,
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }))
    }

    pub(crate) fn community_page(&mut self, cx: &mut Context<Self>) -> Div {
        if !self.community.configured() { return self.community_setup_page(cx); }
        if !self.community.online() { return self.community_state_page(cx); }
        self.community_board(cx)
    }

    fn community_setup_page(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(14.)).child(ui::page_head(
            tr("Community"),
            tr("A moderated bulletin board for Dusk players. Configure a server address to connect; the launcher never hosts one itself."),
        ));
        let url_field = self.c_field(Field::ServerUrl, tr("https://community.example.org"), 440., cx);
        let connect = ui::button(SharedString::from("community-connect"), SharedString::from(tr("Connect").to_string()), Kind::Primary, &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_connect_server(); cx.notify(); }));
        body = body.child(div().flex().flex_col().gap(px(8.)).max_w(px(520.))
            .child(c_text(&t, 14., FontWeight::SEMIBOLD, ink::FULL, "Community server address"))
            .child(field_block(&t, tr("Address"), url_field))
            .child(connect));
        if let Some(env) = crate::community_client::env_url() {
            body = body.child(c_text(&t, 12.5, FontWeight::NORMAL, ink::NOTE, format!("DUSK_COMMUNITY_URL is set: {env}")));
        }
        body
    }

    fn community_state_page(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(14.)).child(ui::page_head(tr("Community"), tr("The community server hasn't answered.")));
        if let Some(err) = &self.community.health_error {
            body = body.child(banner(&t, NoticeTone::Danger, err.clone()));
        } else {
            body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::NOTE, "Checking the community server…"));
        }
        body = body.child(ui::quiet(SharedString::from("community-retry"), tr("Retry"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_check_health(); cx.notify(); })));
        body = body.child(ui::quiet(SharedString::from("community-edit-server"), tr("Edit server address"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_open_server_edit(); cx.notify(); })));
        if self.community.server_edit {
            let field = self.c_field(Field::ServerUrl, tr("https://community.example.org"), 440., cx);
            let connect = ui::button(SharedString::from("community-connect2"), SharedString::from(tr("Connect").to_string()), Kind::Primary, &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_connect_server(); cx.notify(); }));
            body = body.child(div().flex().flex_col().gap(px(8.)).child(field).child(connect));
        }
        body
    }

    fn community_auth_card(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let register = self.community.auth_register;
        let mut card = div().flex().flex_col().gap(px(10.)).max_w(px(520.));
        card = card.child(c_text(&t, 16., FontWeight::SEMIBOLD, ink::FULL, if register { "Create a Dusk Community account" } else { "Sign in to Dusk Community" }));
        let username_field = self.c_field(Field::AuthUsername, tr("username"), 360., cx);
        card = card.child(field_block(&t, tr("Username"), username_field));
        if register {
            let display_field = self.c_field(Field::AuthDisplay, tr("display name"), 360., cx);
            card = card.child(field_block(&t, tr("Display name"), display_field));
        }
        let password_field = self.c_field(Field::AuthPassword, tr("password"), 360., cx);
        card = card.child(field_block(&t, tr("Password"), password_field));
        if let Some(error) = &self.community.auth_error {
            card = card.child(banner(&t, NoticeTone::Danger, error.clone()));
        }
        let submit = ui::button(
            SharedString::from(if register { "community-register" } else { "community-signin" }),
            SharedString::from(tr(if register { "Create account" } else { "Sign in" }).to_string()),
            Kind::Primary, &t,
        ).on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_auth_submit(); cx.notify(); }));
        card = card.child(submit);
        let switch = ui::quiet(SharedString::from("community-auth-switch"), tr(if register { "Sign in instead" } else { "Create an account instead" }), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_open_auth(!this.community.auth_register); cx.notify(); }));
        card = card.child(switch);
        card
    }
    fn community_board(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(14.));
        body = body.child(ui::page_head(tr("Community"), tr("Posts, screenshots, server listings and announcements from Dusk players. Every submission is checked before publication; ambiguous or reported content goes to a moderator.")));
        if let Some(row) = self.community_notice(cx) { body = body.child(row); }

        // Top actions
        let mut actions = div().flex().flex_wrap().items_center().gap(px(8.));
        if let Some(me) = &self.community.me {
            actions = actions.child(chip(&t, format!("Signed in as @{}", me.username)));
            actions = actions.child(ui::quiet(SharedString::from("community-signout"), tr("Sign out"), 36., &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_logout(); cx.notify(); })));
        } else {
            actions = actions.child(ui::quiet(SharedString::from("community-open-signin"), tr("Sign in"), 36., &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_open_auth(false); cx.notify(); })));
            actions = actions.child(ui::button(SharedString::from("community-open-register"), SharedString::from(tr("Create account").to_string()), Kind::Primary, &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_open_auth(true); cx.notify(); })));
        }
        actions = actions.child(ui::quiet(SharedString::from("community-server-edit"), tr("Server address"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if this.community.server_edit { this.c_close_server_edit(); } else { this.c_open_server_edit(); }
                cx.notify();
            })));
        body = body.child(actions);
        if self.community.server_edit {
            let field = self.c_field(Field::ServerUrl, tr("https://community.example.org"), 440., cx);
            let connect = ui::button(SharedString::from("community-connect3"), SharedString::from(tr("Connect").to_string()), Kind::Primary, &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_connect_server(); cx.notify(); }));
            body = body.child(div().flex().flex_col().gap(px(8.)).max_w(px(520.)).child(field_block(&t, tr("Server address"), field)).child(connect));
        }
        if self.community.auth_open || self.community.me.is_none() {
            body = body.child(self.community_auth_card(cx));
        }

        // Tabs
        let mut tabs = div().flex().flex_wrap().items_center().gap(px(4.));
        for (tab, label) in [(Tab::Feed, "Feed"), (Tab::Notifications, "Notifications"), (Tab::Safety, "Safety")] {
            let on = self.community.tab == tab;
            let l = label.to_string();
            tabs = tabs.child(ui::quiet(SharedString::from(format!("community-tab-{label}")), l, 32., &t)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| { this.c_go_tab(tab); cx.notify(); })));
            if on { /* visual handled by selection state elsewhere; keep simple */ }
        }
        if self.community.staff() {
            tabs = tabs.child(ui::quiet(SharedString::from("community-tab-moderation"), "Moderation".to_string(), 32., &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_go_tab(Tab::Moderation); cx.notify(); })));
        }
        body = body.child(tabs);

        let content = match self.community.tab {
            Tab::Feed => {
                if self.community.composer_open { self.composer_view(cx) }
                else if self.community.open_post.is_some() || self.community.post_requested.is_some() { self.post_detail(cx) }
                else { self.feed_view(cx) }
            }
            Tab::Notifications => self.notifications_view(cx),
            Tab::Safety => self.safety_view(cx),
            Tab::Moderation => if self.community.staff() { self.community_mod(cx) } else { self.feed_view(cx) },
        };
        body.child(content)
    }

    fn feed_view(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(14.)).min_w_0();
        let mut row = div().flex().flex_wrap().items_center().gap(px(8.));
        row = row.child(self.c_field(Field::FeedSearch, tr("Search posts"), 300., cx));
        row = row.child(ui::quiet(SharedString::from("community-search"), tr("Search"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_search_feed(); cx.notify(); })));
        row = row.child(ui::quiet(SharedString::from("community-refresh"), tr("Refresh"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_refresh_feed(); cx.notify(); })));
        row = row.child(ui::button(SharedString::from("community-new-post"), SharedString::from(tr("New post").to_string()), Kind::Primary, &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_open_composer(); cx.notify(); })));
        body = body.child(row);

        // Category filter (simple)
        let mut cats = div().flex().flex_wrap().items_center().gap(px(4.));
        let all_on = self.community.feed_category.is_none();
        cats = cats.child(ui::quiet(SharedString::from("community-cat-all"), tr("All"), 32., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_set_category(None); cx.notify(); })));
        for cat in Category::ALL {
            if cat == Category::Announcements && !self.community.staff() { continue; }
            let label = cat.label().to_string();
            cats = cats.child(ui::quiet(SharedString::from(format!("community-cat-{label}")), label, 32., &t)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| { this.c_set_category(Some(cat)); cx.notify(); })));
        }
        body = body.child(cats);
        let _ = all_on;

        if self.community.feed_loading && self.community.feed.is_empty() {
            body = body.child(c_text(&t, 14., FontWeight::NORMAL, ink::NOTE, "Loading posts…"));
            return body;
        }
        if let Some(err) = &self.community.feed_error {
            body = body.child(banner(&t, NoticeTone::Danger, err.clone()));
            return body;
        }
        if self.community.feed.is_empty() {
            body = body.child(c_text(&t, 14., FontWeight::NORMAL, ink::NOTE, "No posts yet."));
            return body;
        }
        for post in self.community.feed.clone() {
            body = body.child(self.post_card(post, cx));
        }
        if self.community.next_cursor.is_some() {
            body = body.child(ui::quiet(SharedString::from("community-load-more"), tr("Load more"), 36., &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { if !this.community.feed_loading { this.c_load_feed(true); } cx.notify(); })));
        }
        body
    }

    fn post_card(&mut self, post: PostView, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let post_id = post.id.clone();
        let mut card = div().flex().flex_col().gap(px(8.)).w_full().min_w_0().p(px(14.))
            .rounded(px(radius::PANEL)).bg(ui::white(0.03)).border_1().border_color(ui::white(crate::glass_ui::edge::REST));
        let mut head = div().flex().flex_wrap().items_center().gap(px(8.));
        head = head.child(chip(&t, post.category.label().to_string()));
        head = head.child(c_text(&t, 12., FontWeight::NORMAL, ink::QUIET, when(post.created_at)));
        if post.pinned { head = head.child(chip(&t, "Pinned")); }
        if post.locked { head = head.child(chip(&t, "Locked")); }
        if !post.state.is_public() { head = head.child(chip(&t, post.state.label().to_string())); }
        card = card.child(head);
        card = card.child(c_text(&t, 13., FontWeight::NORMAL, ink::QUIET, format!("{} @{}", post.author.display_name, post.author.username)));
        card = card.child(div().id(SharedString::from(format!("community-post-title-{post_id}"))).cursor_pointer()
            .child(c_text(&t, 18., FontWeight::SEMIBOLD, ink::FULL, post.title.clone()))
            .on_click(cx.listener({
                let id = post_id.clone();
                move |this, _: &ClickEvent, _, cx| { this.c_open_post(&id); cx.notify(); }
            })));
        card = card.child(c_text(&t, 14., FontWeight::NORMAL, ink::BODY, truncate_excerpt(&post.body, 260)));
        if let Some(server) = &post.server {
            card = card.child(c_text(&t, 12.5, FontWeight::NORMAL, ink::NOTE, format!("Server: {} ({}) {}", server.name, server.address, if server.whitelist { "· whitelist" } else { "" })));
        }
        if let Some(lfg) = &post.lfg {
            card = card.child(c_text(&t, 12.5, FontWeight::NORMAL, ink::NOTE, format!("Looking for {} player(s) · {} {}", lfg.players, lfg.version, lfg.region)));
        }
        let mut foot = div().flex().flex_wrap().items_center().gap(px(8.));
        foot = foot.child(ui::quiet(SharedString::from(format!("community-like-{post_id}")), format!("Like · {}", post.reactions.like), 32., &t)
            .on_click(cx.listener({ let id = post_id.clone(); move |this, _: &ClickEvent, _, cx| { this.c_react(TargetKind::Post, &id, ReactionKind::Like); cx.notify(); } })));
        foot = foot.child(ui::quiet(SharedString::from(format!("community-helpful-{post_id}")), format!("Helpful · {}", post.reactions.helpful), 32., &t)
            .on_click(cx.listener({ let id = post_id.clone(); move |this, _: &ClickEvent, _, cx| { this.c_react(TargetKind::Post, &id, ReactionKind::Helpful); cx.notify(); } })));
        foot = foot.child(c_text(&t, 12., FontWeight::NORMAL, ink::NOTE, format!("{} comments · {} pts", post.comment_count, post.score)));
        foot = foot.child(ui::quiet(SharedString::from(format!("community-open-{post_id}")), tr("Open"), 32., &t)
            .on_click(cx.listener({ let id = post_id.clone(); move |this, _: &ClickEvent, _, cx| { this.c_open_post(&id); cx.notify(); } })));
        card.child(foot)
    }
    fn post_detail(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(14.));
        body = body.child(ui::quiet(SharedString::from("community-post-back"), tr("Back to feed"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_back_to_feed(); cx.notify(); })));
        let Some(post) = self.community.open_post.clone() else {
            body = body.child(c_text(&t, 14., FontWeight::NORMAL, ink::NOTE, "Loading post…"));
            return body;
        };
        body = body.child(self.post_card(post.clone(), cx));

        if post.can_delete {
            let del = if self.community.confirm_delete_post {
                ui::quiet(SharedString::from("community-post-confirm-delete"), tr("Confirm delete"), 32., &t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_delete_post(); cx.notify(); }))
            } else {
                ui::quiet(SharedString::from("community-post-delete"), tr("Delete"), 32., &t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.community.confirm_delete_post = true; cx.notify(); }))
            };
            body = body.child(del);
        }
        if self.community.me.is_some() {
            body = body.child(ui::quiet(SharedString::from("community-post-report"), tr("Report post"), 32., &t)
                .on_click(cx.listener({
                    let id = post.id.clone();
                    let excerpt = truncate_excerpt(&post.title, 80);
                    move |this, _: &ClickEvent, _, cx| { this.c_open_report(TargetKind::Post, &id, "Post".into(), excerpt.clone()); cx.notify(); }
                })));
        }

        body = body.child(c_text(&t, 15., FontWeight::SEMIBOLD, ink::FULL, format!("Comments ({})", post.comment_count)));
        if self.community.comments_loading && self.community.comments.is_empty() {
            body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::NOTE, "Loading comments…"));
        } else if self.community.comments.is_empty() {
            body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::NOTE, "No comments yet."));
        } else {
            for comment in self.community.comments.clone() {
                let mut row = div().flex().flex_col().gap(px(4.)).w_full().pl(px(if comment.parent_id.is_some() { 24. } else { 0. }));
                row = row.child(c_text(&t, 13., FontWeight::MEDIUM, ink::FULL, format!("{} @{}", comment.author.display_name, comment.author.username)));
                row = row.child(c_text(&t, 12., FontWeight::NORMAL, ink::QUIET, when(comment.created_at)));
                row = row.child(c_text(&t, 14., FontWeight::NORMAL, ink::BODY, comment.body.clone()));
                let mut actions = div().flex().flex_wrap().gap(px(8.));
                actions = actions.child(ui::quiet(SharedString::from(format!("community-comment-like-{}", comment.id)), format!("Like · {}", comment.reactions.like), 32., &t)
                    .on_click(cx.listener({ let id = comment.id.clone(); move |this, _: &ClickEvent, _, cx| { this.c_react(TargetKind::Comment, &id, ReactionKind::Like); cx.notify(); } })));
                if comment.can_delete {
                    actions = actions.child(ui::quiet(SharedString::from(format!("community-comment-delete-{}", comment.id)), tr("Delete"), 32., &t)
                        .on_click(cx.listener({ let id = comment.id.clone(); move |this, _: &ClickEvent, _, cx| { this.c_delete_comment(&id); cx.notify(); } })));
                }
                if self.community.me.is_some() {
                    actions = actions.child(ui::quiet(SharedString::from(format!("community-comment-report-{}", comment.id)), tr("Report"), 32., &t)
                        .on_click(cx.listener({ let id = comment.id.clone(); let ex = truncate_excerpt(&comment.body, 80); move |this, _: &ClickEvent, _, cx| { this.c_open_report(TargetKind::Comment, &id, "Comment".into(), ex.clone()); cx.notify(); } })));
                }
                row = row.child(actions);
                body = body.child(row);
            }
        }

        if !post.locked {
            if self.community.me.is_none() {
                body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::NOTE, "Sign in to comment."));
            } else if !self.community.can_write() {
                body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::NOTE, "Your account is suspended or banned, so it can't comment."));
            } else {
                body = body.child(self.c_area(AreaField::CommentBody, tr("Write a comment…"), 120., cx));
                body = body.child(ui::button(SharedString::from("community-comment-submit"), SharedString::from(tr("Post comment").to_string()), Kind::Primary, &t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_submit_comment(); cx.notify(); })));
            }
        } else {
            body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::NOTE, "This post is locked."));
        }
        body
    }

    fn composer_view(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(14.)).max_w(px(720.));
        body = body.child(ui::quiet(SharedString::from("community-composer-cancel"), tr("Cancel"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_close_composer(); cx.notify(); })));
        body = body.child(c_text(&t, 16., FontWeight::SEMIBOLD, ink::FULL, "New post"));
        // Category selector
        let mut cats = div().flex().flex_wrap().items_center().gap(px(4.));
        for cat in Category::ALL {
            if cat == Category::Announcements && !self.community.staff() { continue; }
            let label = cat.label().to_string();
            cats = cats.child(ui::quiet(SharedString::from(format!("community-compose-cat-{label}")), label, 32., &t)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| { this.community.compose_category = cat; cx.notify(); })));
        }
        body = body.child(div().flex().flex_col().gap(px(6.)).child(c_text(&t, 12.5, FontWeight::MEDIUM, ink::MUTED, "Category")).child(cats).child(c_text(&t, 12., FontWeight::NORMAL, ink::QUIET, self.community.compose_category.description().to_string())));
        body = body.child(field_block(&t, tr("Title"), self.c_field(Field::PostTitle, tr("Title"), 520., cx)));
        body = body.child(self.c_area(AreaField::PostBody, tr("Write your post…"), 180., cx));
        body = body.child(ui::button(SharedString::from("community-composer-submit"), SharedString::from(tr("Post").to_string()), Kind::Primary, &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_submit_post(); cx.notify(); })));
        body = body.child(c_text(&t, 12., FontWeight::NORMAL, ink::NOTE, "Automated moderation checks every post; ambiguous or reported content goes to a moderator."));
        body
    }

    fn notifications_view(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(10.));
        if self.community.me.is_none() {
            body = body.child(c_text(&t, 14., FontWeight::NORMAL, ink::NOTE, "Sign in to see notifications."));
            return body;
        }
        body = body.child(ui::quiet(SharedString::from("community-notify-refresh"), tr("Refresh"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_load_notifications(); cx.notify(); })));
        if self.community.notifications.is_empty() {
            body = body.child(c_text(&t, 14., FontWeight::NORMAL, ink::NOTE, "No notifications."));
            return body;
        }
        for (i, n) in self.community.notifications.clone().iter().enumerate() {
            let mut row = div().flex().flex_col().gap(px(2.)).w_full();
            row = row.child(c_text(&t, 14., if n.read { FontWeight::NORMAL } else { FontWeight::SEMIBOLD }, ink::FULL, n.text.clone()));
            row = row.child(c_text(&t, 12., FontWeight::NORMAL, ink::QUIET, when(n.created_at)));
            body = body.child(row);
            let _ = i;
        }
        body
    }

    fn safety_view(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(10.));
        body = body.child(c_text(&t, 14., FontWeight::SEMIBOLD, ink::FULL, "Safety and reports"));
        body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::BODY, "Dusk Community has no private messaging. Reports cover posts, comments and profiles. Concerns about a child's safety are urgent and go to the urgent queue; moderators do not engage offenders. Appeals are reviewed by a different moderator where possible."));
        if self.community.me.is_none() {
            body = body.child(c_text(&t, 14., FontWeight::NORMAL, ink::NOTE, "Sign in to see your reports, actions and appeals."));
            return body;
        }
        body = body.child(ui::quiet(SharedString::from("community-safety-refresh"), tr("Refresh"), 36., &t)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_load_safety(); cx.notify(); })));
        if !self.community.my_reports.is_empty() {
            body = body.child(c_text(&t, 13., FontWeight::SEMIBOLD, ink::FULL, "Your reports"));
            for r in self.community.my_reports.clone() {
                body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::BODY, format!("{} — {} ({})", r.target_excerpt, r.reason.label(), r.status.label())));
            }
        }
        if !self.community.my_actions.is_empty() {
            body = body.child(c_text(&t, 13., FontWeight::SEMIBOLD, ink::FULL, "Actions on your account"));
            for a in self.community.my_actions.clone() {
                let mut row = div().flex().flex_col().gap(px(2.));
                row = row.child(c_text(&t, 13., FontWeight::NORMAL, ink::BODY, format!("{}: {}", human_action(&a.action), a.reason)));
                if a.can_appeal && a.appeal_status.is_none() {
                    let aid = a.id.clone();
                    row = row.child(ui::quiet(SharedString::from(format!("community-appeal-{}", a.id)), tr("Appeal"), 32., &t)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| { this.c_open_appeal(&aid); cx.notify(); })));
                }
                body = body.child(row);
            }
        }
        if let Some(action_id) = self.community.appeal_for.clone() {
            let _ = action_id;
            body = body.child(self.c_area(AreaField::AppealBody, tr("Explain why this action should be reconsidered (at least 10 characters)"), 120., cx));
            body = body.child(div().flex().gap(px(8.))
                .child(ui::button(SharedString::from("community-appeal-submit"), SharedString::from(tr("Submit appeal").to_string()), Kind::Primary, &t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_file_appeal(); cx.notify(); })))
                .child(ui::quiet(SharedString::from("community-appeal-cancel"), tr("Cancel"), 36., &t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_close_appeal(); cx.notify(); }))));
        }
        if !self.community.my_appeals.is_empty() {
            body = body.child(c_text(&t, 13., FontWeight::SEMIBOLD, ink::FULL, "Your appeals"));
            for a in self.community.my_appeals.clone() {
                body = body.child(c_text(&t, 13., FontWeight::NORMAL, ink::BODY, format!("{} — {}", a.action, a.status.label())));
            }
        }
        body
    }

    fn community_notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (tone, message) = self.community.notice.clone()?;
        let t = self.theme;
        let row = div().flex().items_center().gap(px(8.)).w_full()
            .child(banner(&t, tone, message))
            .child(ui::quiet(SharedString::from("community-notice-dismiss"), tr("Dismiss"), 32., &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_dismiss_notice(); cx.notify(); })));
        Some(row)
    }

    pub(crate) fn community_overlay(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (target_label, excerpt, reason, err) = {
            let form = self.community.report.as_ref()?;
            (form.target_label.clone(), form.excerpt.clone(), form.reason, form.error.clone())
        };
        let t = self.theme;
        let mut card = ui::dialog_plate(radius::MODAL).id("community-report-card").occlude()
            .flex().flex_col().gap(px(10.)).w_full().max_w(px(560.)).p(px(20.));
        card = card.child(c_text(&t, 18., FontWeight::SEMIBOLD, ink::FULL, format!("Report {}", target_label)));
        card = card.child(c_text(&t, 13., FontWeight::NORMAL, ink::NOTE, excerpt));
        for r in ReportReason::ALL {
            let on = reason == Some(r);
            let label = r.label().to_string();
            let row = div().id(SharedString::from(format!("community-report-reason-{label}")))
                .flex().items_center().gap(px(8.)).w_full().px(px(10.)).py(px(8.))
                .rounded(px(radius::ROW)).border_1()
                .border_color(if on { t.accent } else { ui::white(crate::glass_ui::edge::REST) })
                .bg(if on { ui::white(0.08) } else { ui::white(0.03) })
                .cursor_pointer()
                .child(c_text(&t, 13., if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, ink::FULL, label))
                .child(c_text(&t, 12., FontWeight::NORMAL, ink::QUIET, r.description().to_string()))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| { this.c_pick_report_reason(r); cx.notify(); }));
            card = card.child(row);
        }
        if let Some(err) = err { card = card.child(banner(&t, NoticeTone::Danger, err)); }
        card = card.child(self.c_area(AreaField::ReportDetails, tr("What should moderators know? (optional)"), 90., cx));
        card = card.child(div().flex().gap(px(8.))
            .child(ui::button(SharedString::from("community-report-submit"), SharedString::from(tr("Submit report").to_string()), Kind::Primary, &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_report_submit(); cx.notify(); })))
            .child(ui::quiet(SharedString::from("community-report-cancel"), tr("Cancel"), 36., &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.c_close_report(); cx.notify(); }))));
        Some(div().id("community-report-dialog").absolute().top_0().left_0().size_full().flex().items_center().justify_center().p(px(24.)).occlude()
            .child(ui::scrim_backdrop())
            .child(div().absolute().top_0().left_0().size_full().bg(ui::scrim()).on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| { this.c_close_report(); cx.notify(); })))
            .child(card).into_any_element())
    }
}
