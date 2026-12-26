//! The official game: the platform's game (`dusk-game`) with Dusk's own in-game parts
//! plugged in through the platform's hooks (docs/layers.md, "How a Dusk crate plugs in").
//! The release builds ship its executable under the game's name, `dusk-client`
//! (`game-build.yml`); dusk-client keeps its own plain executable.
//!
//! Each Dusk crate that runs in the game gives a `&'static` value implementing
//! `dusk_platform::hooks::Hooks`, and its settings store and pages if it has any, and
//! [`register`] adds them. Nothing here depends on an engine crate.
#![forbid(unsafe_code)]

mod mod_audio;

use dusk_platform::hooks::{self, Hooks};
use dusk_platform::{mod_links, pages, settings};

/// Every Dusk part in the game, in the order its hooks run.
const PARTS: [&dyn Hooks; 7] = [
    // The anonymous "I'm playing" ping.
    &dusk_heartbeat::HOOKS,
    // Play with Friends: `friend:` addresses join through its tunnel.
    &dusk_friends::game::HOOKS,
    // The official server in the player's server list.
    &dusk_official_servers::HOOKS,
    // "Playing Dusk" on the player's Discord profile.
    &dusk_discord::HOOKS,
    // The player's own name over their head in third person (docs/extras.md).
    &dusk_name_tag::HOOKS,
    // /pregen in the player's own worlds (docs/extras.md).
    &dusk_pregen::HOOKS,
    // Open and Share for saved performance captures.
    &dusk_perf_share::HOOKS,
];
/// Their settings, in the player's settings files.
const STORES: [&dyn settings::Store; 4] = [
    &dusk_discord::SETTING,
    &dusk_name_tag::SETTING,
    &dusk_pregen::SETTING,
    &mod_audio::SETTING,
];
/// Their rows and pages in the options screens.
const PAGES: [&dyn pages::Page; 4] = [
    &dusk_discord::SECTION,
    &dusk_name_tag::SECTION,
    &dusk_pregen::SECTION,
    &mod_audio::SECTION,
];

/// The product chooses the built-in Mods screen entries' outside links.
static MOD_LINKS: [mod_links::Links; 2] = [
    mod_links::Links {
        id: "minecraft",
        license: None,
        homepage: Some(dusk_addresses::MINECRAFT_WEBSITE),
        issues: Some(dusk_addresses::MINECRAFT_ISSUES),
    },
    mod_links::Links {
        id: "dusk",
        license: Some(dusk_addresses::LICENSE),
        homepage: Some(dusk_addresses::WEBSITE),
        issues: Some(dusk_addresses::ISSUES),
    },
];

/// Registers Dusk's in-game parts with the game. The executable calls it before it runs the
/// game, and so does the launcher's generated executable for native mods.
pub fn register() {
    // Dusk's mark in the windows and the taskbar (branding: the plain game keeps the default
    // icon), and the menus' look, here too for the native-mod executable, which starts the game
    // without `dusk_game::main`.
    dusk_game::set_icon_png(dusk_theme::ICON_PNG);
    dusk_game::set_launcher_download(dusk_addresses::LAUNCHER_DOWNLOAD);
    dusk_game::give_menu_look();
    dusk_game::register_builtin_mod(dusk_game::BuiltinMod {
        built: dusk_inventory::BUILT,
        manifest_toml: dusk_inventory::MANIFEST_TOML,
        entry: dusk_inventory::entry,
        legacy_preferences: dusk_inventory::settings::legacy_preferences,
    });

    dusk_game::register_builtin_mod(dusk_game::BuiltinMod {
        built: dusk_player_esp::BUILT,
        manifest_toml: dusk_player_esp::MANIFEST_TOML,
        entry: dusk_player_esp::entry,
        legacy_preferences: dusk_player_esp::settings::legacy_preferences,
    });
    let late = PARTS.into_iter().map(hooks::register);
    let late = late.chain(STORES.into_iter().map(settings::register));
    let late = late.chain(MOD_LINKS.iter().map(mod_links::register));
    for result in late.chain(PAGES.into_iter().map(pages::register)) {
        if let Err(e) = result {
            // The executable registered after starting the game: a bug, not a player's problem.
            log::warn!("Dusk: an in-game part did not register: {e}");
        }
    }
}
