//! Setting registration for the built-in `player_esp` client mod.

use mod_api::{ClientHost, Registrar, SettingSpec};

pub const MOD_ID: &str = "player_esp";
pub const KEY_ENABLED: &str = "enabled";

pub fn register(reg: &mut dyn Registrar) {
    let mut enabled = SettingSpec::toggle(KEY_ENABLED, "dusk.player_esp.enabled", false);
    enabled.tooltip = Some("dusk.player_esp.enabled.tooltip".into());
    let _ = reg.register_setting(enabled);
}

pub fn read_enabled(host: &dyn ClientHost) -> bool {
    match host.setting(MOD_ID, KEY_ENABLED).as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => false,
    }
}

/// No legacy extras migration for this mod.
pub fn legacy_preferences(
    _text: &str,
    _setting: &mut dyn FnMut(&str, bool),
    _binding: &mut dyn FnMut(&str, String),
) {
}
