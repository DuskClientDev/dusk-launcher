//! The title screen's splash text (`SplashManager`), moved out of `title.rs` unchanged.
use dusk_core::random::RandomSource;

const DUSK_MEMES: &[&str] = &[
    "also try Minecraft! wait...",
    "Powered by vibes and wgpu",
    "No shaders were harmed*",
    "100% more dusk than dawn",
    "It runs (mostly)",
    "Floating island certified",
    "My GPU is sweating",
    "Not a bug, it's a feature",
    "Made in Rust, fueled by chaos",
    "Hello? Is this thing on?",
    "Now with 3D menu!",
    "pls don't crash",
    "One more compile...",
    "When in doubt, cargo clean",
    "This splash is self-aware",
    "Dusk > Midnight",
    "Zoom mod goes brrrr",
    "I see you looking at the island",
    "Totally not a Minecraft clone",
    "Works on my machine",
];

pub(crate) fn choose_splash(_text: &str, index: usize, date: (u32, u32)) -> Option<String> {
    // Special dates still win.
    let special = match date {
        (12, 24) => Some("Merry X-mas!"),
        (1, 1) => Some("Happy new year!"),
        (10, 31) => Some("OOoooOOOoooo! Spooky!"),
        _ => None,
    };
    if let Some(special) = special {
        return Some(special.to_owned());
    }
    DUSK_MEMES
        .get(index.checked_rem(DUSK_MEMES.len())?)
        .map(|s| (*s).to_owned())
}
/// `SplashManager.prepare`: the splash list. Blank lines are kept; only the
/// hidden splash is dropped.
pub(super) fn splash_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|s| dusk_core::random::java_string_hash(s.encode_utf16()) != 125780783)
}

/// `SplashManager.getSplash`: outside the special dates, a one in `size` roll
/// (`nextInt(size) == 42`) shows the logged-in player's name instead of a splash.
pub(super) fn rolls_user_splash(
    text: &str,
    random: &mut impl RandomSource,
    date: (u32, u32),
) -> bool {
    if matches!(date, (12, 24) | (1, 1) | (10, 31)) {
        return false;
    }
    let size = DUSK_MEMES.len();
    i32::try_from(size).is_ok_and(|size| size > 0 && random.next_int_bound(size) == Ok(42))
}
