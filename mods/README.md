# Dusk mods

This folder contains local example client mods for Dusk. Each one is a standalone Rust crate built to a
sandboxed WebAssembly `.hmod` package (Dusk API 0.2, client side, MIT licensed).

## Included mods

- **`zoom/`** — hold **C** to zoom, then use the mouse wheel or **Up/Down** arrow keys to zoom in/out.
- **`coords_hud/`** — HUD panel with position, block coordinates, facing direction, biome and world day/time.
- **`fps_hud/`** — smoothed FPS and frame-time readout in the top-right corner of the HUD.
- **`fullbright_toggle/`** — press **G** to toggle fullbright, with action-bar feedback (listed under
  Options > Controls so it can be rebound).

HUD overlays hide while a screen is open, when the HUD is hidden with F1, and while F3's debug screen is
visible.

## Building

From a Dusk checkout with `cargo-dusk-mod` built (`target/debug/cargo-dusk-mod`):

```sh
cd mods/<id>
PATH="$PWD/../../target/debug:$PATH" cargo dusk-mod build --wasm
```

The package is written to `target/dusk-mod/<id>.hmod`. Validate it with:

```sh
../../target/debug/cargo-dusk-mod check target/dusk-mod/<id>.hmod
```

## Installing in an instance

Copy the built `<id>.hmod` into the instance's `dusk-mods/` folder and add `mod.<id>:true` to
`dusk-mods.txt` beside `options.txt`, then restart the game. Do not use manual `mod-browser.json` edits or
inject native packages into `dusk-native-mods/`.
