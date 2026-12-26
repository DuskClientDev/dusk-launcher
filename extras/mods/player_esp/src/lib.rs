//! Simple client mod that toggles a player-head ESP overlay.
//!
//! Enable/disable from Dusk mod settings: `player_esp.enabled`.
//! When enabled, it draws a visible on-screen ESP marker overlay.

#![forbid(unsafe_code)]

pub mod settings;

use mod_api::{
    ClientHost, DrawContext, Hooks, ModEntry, Registrar, RegistrationContext,
    ScreenRenderForegroundEvent, Side,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Embedded manifest for `player_esp`.
pub const MANIFEST_TOML: &str = include_str!("../dusk-mod.toml");

pub use settings::MOD_ID;

/// Static built-in identity descriptor for `dusk-mod-host`.
pub const BUILT: mod_api::__private::native::BuiltMod = mod_api::__private::native::BuiltMod {
    id: MOD_ID,
    version: "0.1.0",
    side: Side::Client,
};

/// Construct the `ModEntry` for `player_esp`.
pub fn entry() -> ModEntry {
    ModEntry::new(MOD_ID, Box::new(PlayerEsp::default()))
}

#[derive(Default)]
pub struct PlayerEsp {
    enabled: AtomicBool,
}

#[mod_api::dusk_mod]
impl Hooks for PlayerEsp {
    fn register(&self, reg: &mut dyn Registrar, _cx: &RegistrationContext) {
        settings::register(reg);
    }

    fn screen_render_foreground(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenRenderForegroundEvent<'_>,
    ) {
        let enabled = settings::read_enabled(host);
        self.enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            return;
        }
        draw_overlay(event.draw);
    }
}

fn draw_overlay(draw: &mut dyn DrawContext) {
    // Simple toggleable ESP-style overlay: corner brackets + head box marker.
    // This is intentionally lightweight and uses only the screen draw hook.
    let border = 0xFF00_FF66;
    let fill = 0x3300_FF66;

    // "Head" marker box near top-center.
    let x = 12.0;
    let y = 12.0;
    let w = 16.0;
    let h = 16.0;
    draw.fill([x, y, w, h], fill);
    // Border
    draw.fill([x, y, w, 1.0], border);
    draw.fill([x, y + h - 1.0, w, 1.0], border);
    draw.fill([x, y, 1.0, h], border);
    draw.fill([x + w - 1.0, y, 1.0, h], border);
    // Corner ticks (ESP look)
    draw.fill([x - 2.0, y - 2.0, 5.0, 1.0], border);
    draw.fill([x - 2.0, y - 2.0, 1.0, 5.0], border);
    draw.fill([x + w - 3.0, y - 2.0, 5.0, 1.0], border);
    draw.fill([x + w + 1.0, y - 2.0, 1.0, 5.0], border);
    draw.fill([x - 2.0, y + h + 1.0, 5.0, 1.0], border);
    draw.fill([x - 2.0, y + h - 3.0, 1.0, 5.0], border);
    draw.fill([x + w - 3.0, y + h + 1.0, 5.0, 1.0], border);
    draw.fill([x + w + 1.0, y + h - 3.0, 1.0, 5.0], border);

    // Small label bars to indicate "ESP ON".
    draw.fill([x + 20.0, y + 3.0, 18.0, 2.0], border);
    draw.fill([x + 20.0, y + 7.0, 14.0, 2.0], border);
    draw.fill([x + 20.0, y + 11.0, 10.0, 2.0], border);
}
