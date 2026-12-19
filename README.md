# Dusk Launcher

Dusk Launcher is a Rust/GPUI desktop launcher for Dusk and Minecraft: Java Edition.

## Features

- Install and launch Dusk builds
- Play Minecraft: Java Edition versions (Mojang versions, including older versions) with automatic download/preparation
- Instance management (separate game folders/settings/mods)
- Mod/modpack/resource pack/shader/data pack browser and installs
- Built-in server hosting tools (Java/Dusk and Bedrock server setup)
- Community tab (native launcher UI)
- Microsoft account sign-in support

## Build

```bash
cd launcher
DUSK_MSA_CLIENT_ID="..." cargo build --release --bin dusk
```

Or use:

```bash
./tools/build-dusk.sh
```

The built binary is placed at `dist/dusk/dusk` by the script.

## Project layout

- `launcher/` — Dusk launcher app (Rust/GPUI)
- `crates/` — shared crates
- `community/` — community backend/client crates
- `tools/` — build and helper scripts
- `docs/` — project documentation

## Notes

- This repository is under active development.
- For launcher-specific details, see [`launcher/README.md`](launcher/README.md).
