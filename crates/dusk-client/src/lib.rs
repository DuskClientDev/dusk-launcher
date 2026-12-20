//! Gameplay and startup, above the reusable client library.
// No `#![recursion_limit]` or other inner attribute dusk-mixins doesn't know here: the
// launcher's dusk-mixins then rejects every native mod targeting this crate (#8169).
#![forbid(unsafe_code)]
extern crate self as dusk_client;
pub use dusk_client_lib::carrier_store;
pub use dusk_client_lib::*;
#[doc(hidden)]
pub mod entry;

// The game's allocator lives in the library, not the executable: the prebuilt game (arismoko/dusk#589) is this crate as a
// dylib, and the allocator must be the one its code and the mods' executable share. The Windows and macOS archives
// build with `system-allocator`: their loaders bind each library to std's own allocator, which everything then
// shares (arismoko/dusk#2394, arismoko/dusk#3877).
#[cfg(not(feature = "system-allocator"))]
#[global_allocator]
static ALLOCATOR: dusk_threads::GameAllocator = dusk_threads::GAME_ALLOCATOR;
pub mod game;
/// The deterministic commands microbenchmark harness, for its example only:
/// not part of the shipped game or the mod surface.
#[cfg(feature = "commands-bench")]
#[doc(hidden)]
pub use game::commands_bench;
/// The deterministic mob-tick microbenchmark harness, for its example only:
/// not part of the shipped game or the mod surface.
#[cfg(feature = "mob-tick-bench")]
#[doc(hidden)]
pub use game::mob_tick_bench;
/// The deterministic structure-reach microbenchmark harness, for its
/// example only: not part of the shipped game or the mod surface.
#[cfg(feature = "structures-reach-bench")]
#[doc(hidden)]
pub use game::structures_bench;
pub mod orb_limits;
pub mod server_impulse;

#[cfg(test)]
mod test_cwd_isolation {
    #[test]
    fn test_binary_starts_in_isolated_game_dir() {
        dusk_threads::test_game_dir::ensure_linked();
        let isolated = dusk_threads::test_game_dir::isolated_dir()
            .expect("test binary should start in a per-binary scratch game directory");
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_ne!(
            std::fs::canonicalize(isolated).unwrap_or_else(|_| isolated.to_path_buf()),
            std::fs::canonicalize(manifest).unwrap_or_else(|_| manifest.to_path_buf()),
        );
    }
}
