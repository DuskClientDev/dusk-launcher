use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ServerStats {
    /// key: server address/id -> play count
    pub plays: HashMap<String, u32>,
    /// key: instance_id -> last/most played server address
    pub last_by_instance: HashMap<String, String>,
}

fn path() -> PathBuf {
    crate::backend::data_dir().join("server_stats.json")
}

pub fn load() -> ServerStats {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(stats: &ServerStats) {
    let p = path();
    if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
    let _ = std::fs::write(p, serde_json::to_string_pretty(stats).unwrap_or_default());
}

pub fn record_play(instance_id: &str, server: &str) {
    let server = server.trim();
    if server.is_empty() { return; }
    let mut stats = load();
    *stats.plays.entry(server.to_string()).or_insert(0) += 1;
    if !instance_id.trim().is_empty() {
        stats.last_by_instance.insert(instance_id.to_string(), server.to_string());
    }
    save(&stats);
}

pub fn most_played_for_instance(instance_id: &str) -> Option<String> {
    let stats = load();
    if let Some(s) = stats.last_by_instance.get(instance_id) {
        if !s.is_empty() { return Some(s.clone()); }
    }
    // fallback: global most played
    stats.plays.into_iter().max_by_key(|(_, c)| *c).map(|(s, _)| s)
}

pub fn most_played_global() -> Option<(String, u32)> {
    let stats = load();
    stats.plays.into_iter().max_by_key(|(_, c)| *c)
}
