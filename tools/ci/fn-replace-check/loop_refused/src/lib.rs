//! Loop rows the build refuses by name: nothing here is compiled into the game.
#[derive(Default)]
struct Mod;

#[mod_api::dusk_mod]
impl mod_api::Hooks for Mod {}
