//! Now playing / media control via MPRIS on Linux, stubs elsewhere.

use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    pub player: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MusicState {
    pub players: Vec<String>,
    pub selected: Option<String>,
    pub now: Option<NowPlaying>,
    pub enabled: bool,
}

impl MusicState {
    pub fn label(&self) -> String {
        match &self.now {
            Some(n) if !n.title.is_empty() || !n.artist.is_empty() => {
                if n.artist.is_empty() {
                    n.title.clone()
                } else if n.title.is_empty() {
                    n.artist.clone()
                } else {
                    format!("{} — {}", n.artist, n.title)
                }
            }
            Some(n) => n.player.clone(),
            None => "No music playing".into(),
        }
    }
}

static STATE: OnceLock<Mutex<MusicState>> = OnceLock::new();

pub fn state() -> &'static Mutex<MusicState> {
    STATE.get_or_init(|| Mutex::new(MusicState { enabled: true, ..Default::default() }))
}

pub fn snapshot() -> MusicState {
    state().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set_enabled(enabled: bool) {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.enabled = enabled;
    if !enabled {
        s.now = None;
    }
}

pub fn select(player: Option<String>) {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.selected = player;
    s.now = None;
}

pub fn refresh() {
    let (enabled, selected) = {
        let s = state().lock().unwrap_or_else(|e| e.into_inner());
        (s.enabled, s.selected.clone())
    };
    if !enabled {
        return;
    }
    let players = players();
    let chosen = selected
        .filter(|p| players.iter().any(|x| x == p))
        .or_else(|| players.iter().find(|p| p.to_lowercase().contains("spotify")).cloned())
        .or_else(|| players.first().cloned());
    let now = chosen.as_deref().and_then(|p| now_playing(p).ok());
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.players = players;
    if s.selected.is_none() {
        s.selected = chosen;
    } else if let Some(sel) = &s.selected {
        if !s.players.iter().any(|p| p == sel) {
            s.selected = chosen;
        }
    }
    s.now = now;
}

pub fn toggle_playback() {
    let player = { state().lock().unwrap_or_else(|e| e.into_inner()).selected.clone() };
    if let Some(p) = player { let _ = play_pause(&p); }
    refresh();
}

pub fn next_track() {
    let player = { state().lock().unwrap_or_else(|e| e.into_inner()).selected.clone() };
    if let Some(p) = player { let _ = next(&p); }
    refresh();
}

pub fn prev_track() {
    let player = { state().lock().unwrap_or_else(|e| e.into_inner()).selected.clone() };
    if let Some(p) = player { let _ = previous(&p); }
    refresh();
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod mpris {
    use super::NowPlaying;
    use std::collections::HashMap;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::OwnedValue;

    const PREFIX: &str = "org.mpris.MediaPlayer2.";

    fn conn() -> Result<Connection, String> {
        Connection::session().map_err(|e| e.to_string())
    }

    pub fn players() -> Vec<String> {
        let Ok(conn) = conn() else { return Vec::new() };
        let Ok(proxy) = Proxy::new(
            &conn,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        ) else {
            return Vec::new();
        };
        let Ok(names): Result<Vec<String>, _> = proxy.call("ListNames", &()) else {
            return Vec::new();
        };
        let mut out: Vec<String> = names
            .into_iter()
            .filter_map(|n| n.strip_prefix(PREFIX).map(|s| s.to_string()))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn prop_str(map: &HashMap<String, OwnedValue>, key: &str) -> String {
        map.get(key)
            .and_then(|v| <String>::try_from(v.clone()).ok())
            .unwrap_or_default()
    }

    fn with_player<T>(player: &str, f: impl FnOnce(&Proxy<'_>) -> Result<T, String>) -> Result<T, String> {
        let conn = conn()?;
        let bus = format!("{PREFIX}{player}");
        let proxy = Proxy::new(&conn, bus.as_str(), "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player")
            .map_err(|e| e.to_string())?;
        f(&proxy)
    }

    pub fn now_playing(player: &str) -> Result<NowPlaying, String> {
        with_player(player, |proxy| {
            let meta: HashMap<String, OwnedValue> = proxy
                .get_property("Metadata")
                .map_err(|e| e.to_string())?;
            let playback: String = proxy
                .get_property("PlaybackStatus")
                .map_err(|e| e.to_string())?;
            let can_play: bool = proxy.get_property("CanPlay").unwrap_or(false);
            let can_pause: bool = proxy.get_property("CanPause").unwrap_or(false);
            let can_next: bool = proxy.get_property("CanGoNext").unwrap_or(false);
            let can_previous: bool = proxy.get_property("CanGoPrevious").unwrap_or(false);
            let title = prop_str(&meta, "xesam:title");
            let artist = meta
                .get("xesam:artist")
                .and_then(|v| <Vec<String>>::try_from(v.clone()).ok())
                .and_then(|v| v.into_iter().next())
                .or_else(|| {
                    meta.get("xesam:artist")
                        .and_then(|v| <String>::try_from(v.clone()).ok())
                })
                .unwrap_or_default();
            Ok(NowPlaying {
                player: player.to_string(),
                title,
                artist,
                playing: playback == "Playing",
                can_play,
                can_pause,
                can_next,
                can_previous,
            })
        })
    }

    fn call(player: &str, method: &str) -> Result<(), String> {
        with_player(player, |proxy| proxy.call::<_, _, ()>(method, &()).map_err(|e| e.to_string()))
    }

    pub fn play_pause(player: &str) -> Result<(), String> { call(player, "PlayPause") }
    pub fn next(player: &str) -> Result<(), String> { call(player, "Next") }
    pub fn previous(player: &str) -> Result<(), String> { call(player, "Previous") }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn players() -> Vec<String> { mpris::players() }
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn players() -> Vec<String> { Vec::new() }

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn now_playing(player: &str) -> Result<NowPlaying, String> { mpris::now_playing(player) }
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn now_playing(_player: &str) -> Result<NowPlaying, String> { Err("Music integration is not supported on this platform.".into()) }

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn play_pause(player: &str) -> Result<(), String> { mpris::play_pause(player) }
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn play_pause(_player: &str) -> Result<(), String> { Err("Not supported".into()) }

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn next(player: &str) -> Result<(), String> { mpris::next(player) }
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn next(_player: &str) -> Result<(), String> { Err("Not supported".into()) }

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn previous(player: &str) -> Result<(), String> { mpris::previous(player) }
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn previous(_player: &str) -> Result<(), String> { Err("Not supported".into()) }
