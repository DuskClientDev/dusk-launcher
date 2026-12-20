//! The Music page: connect Spotify or another media player on this computer through MPRIS, see
//! what is playing and control playback.
use super::*;
use crate::glass_ui::{self as ui, Tone};
use dusk_theme::glass::{ink, radius};

/// A friendly name for an MPRIS player id (`spotify.instance123` -> `Spotify`).
fn player_label(id: &str) -> String {
    let lower = id.to_lowercase();
    let base = lower.split('.').next().unwrap_or(&lower);
    match base {
        "spotify" => "Spotify".into(),
        "vlc" => "VLC".into(),
        "firefox" => "Firefox".into(),
        "chromium" | "chrome" | "google-chrome" => "Chrome".into(),
        "brave" => "Brave".into(),
        "mpv" => "mpv".into(),
        "audacious" => "Audacious".into(),
        "rhythmbox" => "Rhythmbox".into(),
        "elisa" => "Elisa".into(),
        "strawberry" => "Strawberry".into(),
        "cider" => "Cider".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Music".into(),
            }
        }
    }
}

fn card(t: &Theme) -> Div {
    if t.glass {
        crate::glass::plate(radius::PANEL)
    } else {
        crate::widgets::plate(t)
    }
}

fn heading(label: impl Into<SharedString>, t: &Theme) -> Div {
    let label: SharedString = label.into();
    if t.glass {
        ui::card_heading(label)
    } else {
        blocks::pixel(17., FontWeight::SEMIBOLD)
            .text_color(t.ink)
            .child(label)
    }
}

fn note(label: impl Into<SharedString>, t: &Theme) -> Div {
    let label: SharedString = label.into();
    if t.glass {
        ui::card_note(label)
    } else {
        text(theme::UI).text_color(t.muted).child(label)
    }
}

fn track_title(label: impl Into<SharedString>, t: &Theme) -> Div {
    let label: SharedString = label.into();
    if t.glass {
        ui::text(22., FontWeight::SEMIBOLD, ink::FULL)
            .line_height(px(28.))
            .child(label)
    } else {
        blocks::pixel(22., FontWeight::SEMIBOLD)
            .text_color(t.ink)
            .child(label)
    }
}

impl Launcher {
    pub(crate) fn music_page(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let header = page_header(
            "Music",
            "Connect Spotify or another media player on this computer, see what is playing and control it.",
            &t,
        );
        let state = crate::music::snapshot();
        let refresh = button("music-refresh", "Refresh", Kind::Secondary, &t).on_click(
            cx.listener(|_this, _: &ClickEvent, _, cx| {
                crate::music::refresh();
                cx.notify();
            }),
        );
        let mut page = div().flex().flex_col().gap(px(14.)).child(header);

        if state.players.is_empty() {
            return page.child(
                card(&t)
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(10.))
                    .p(px(20.))
                    .child(heading(tr("No music apps found"), &t))
                    .child(note(
                        tr(
                            "Open Spotify, VLC, a browser or another MPRIS-compatible player, \
                            then press Refresh. On Linux, players expose themselves to the \
                            launcher through MPRIS.",
                        ),
                        &t,
                    ))
                    .child(refresh),
            );
        }

        let selected_label = state
            .selected
            .as_deref()
            .map(player_label)
            .unwrap_or_else(|| "Music".into());

        // The players on this computer.
        let mut players_card = card(&t)
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(heading(tr("Music apps"), &t))
                    .child(refresh),
            );
        for player in &state.players {
            let selected = state.selected.as_deref() == Some(player.as_str());
            let label = player_label(player);
            let playing = selected && state.now.as_ref().is_some_and(|n| n.playing);
            let status = if playing {
                tr("Playing").to_string()
            } else if selected {
                tr("Connected").to_string()
            } else {
                tr("Available").to_string()
            };
            let target = player.clone();
            let row = if t.glass {
                ui::row(format!("music-player-{player}"), selected, 12., &t)
                    .child(ui::row_text(
                        label,
                        (
                            if playing { Tone::Live } else { Tone::Off },
                            status,
                        ),
                    ))
                    .on_click(cx.listener(move |_this, _: &ClickEvent, _, cx| {
                        crate::music::select(Some(target.clone()));
                        crate::music::refresh();
                        cx.notify();
                    }))
            } else {
                button(
                    format!("music-player-{player}"),
                    format!("{label} — {status}"),
                    if selected {
                        Kind::Secondary
                    } else {
                        Kind::Ghost
                    },
                    &t,
                )
                .w_full()
                .justify_start()
                .on_click(cx.listener(move |_this, _: &ClickEvent, _, cx| {
                    crate::music::select(Some(target.clone()));
                    crate::music::refresh();
                    cx.notify();
                }))
            };
            players_card = players_card.child(row);
        }

        // What is playing on the chosen player.
        let (title, subtitle, playing) = match &state.now {
            Some(n) => {
                let title = if n.title.is_empty() {
                    tr("Nothing playing").to_string()
                } else {
                    n.title.clone()
                };
                let subtitle = if n.artist.is_empty() {
                    selected_label.clone()
                } else {
                    format!("{} · {}", n.artist, selected_label)
                };
                (title, subtitle, n.playing)
            }
            None => (
                tr("Nothing playing").to_string(),
                selected_label.clone(),
                false,
            ),
        };
        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.))
            .child(
                button("music-prev", "Previous", Kind::Secondary, &t).on_click(
                    cx.listener(|_this, _: &ClickEvent, _, cx| {
                        crate::music::prev_track();
                        cx.notify();
                    }),
                ),
            )
            .child(
                button(
                    "music-play",
                    if playing { "Pause" } else { "Play" },
                    Kind::Primary,
                    &t,
                )
                .on_click(cx.listener(|_this, _: &ClickEvent, _, cx| {
                    crate::music::toggle_playback();
                    cx.notify();
                })),
            )
            .child(
                button("music-next", "Next", Kind::Secondary, &t).on_click(
                    cx.listener(|_this, _: &ClickEvent, _, cx| {
                        crate::music::next_track();
                        cx.notify();
                    }),
                ),
            );
        let now_card = card(&t)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .child(heading(tr("Now playing"), &t))
            .child(track_title(title, &t))
            .child(note(subtitle, &t))
            .child(controls);

        page = page.child(players_card).child(now_card);
        page
    }
}
