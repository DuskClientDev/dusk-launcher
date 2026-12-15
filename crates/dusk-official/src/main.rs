//! The official game executable (docs/layers.md, "How a Dusk crate plugs in").
#![forbid(unsafe_code)]

/// The game identity marker for launcher imports, retained by `main`.
static GAME_IDENTITY: [u8; dusk_game::GAME_IDENTITY.len()] = dusk_game::GAME_IDENTITY;

fn main() {
    dusk_game::run_main(|| {
        std::hint::black_box(&GAME_IDENTITY);
        dusk_official::register();
        dusk_game::main();
    });
}
