#!/bin/sh
# Called inside rust:alpine3.22 by game-build.yml, without release credentials.
set -eu

apk add --no-cache build-base pkgconf linux-headers alsa-lib-dev eudev-dev python3 git bash
git config --global --add safe.directory /work
# Match the shared release/SDK pin, not the image's bundled Rust or the moving stable channel.
bash tools/ci/rustup_install.sh --profile minimal --component llvm-tools
export RUSTUP_TOOLCHAIN="$(cat tools/ci/rust-version)"

# Static musl cannot dlopen the graphics/window libraries. Keep audio and controllers,
# and link against Alpine's native libraries rather than Ubuntu's glibc libraries.
export RUSTFLAGS='-C target-feature=-crt-static'
target=x86_64-unknown-linux-musl
bin="target/$target/release"
cargo build --release --locked --target "$target" \
  -p dusk-official --bin dusk-official -p dusk-ctl --bin dusk-ctl \
  -p dusk-prepare --bin dusk-prepare -p dusk-server --bin dusk-server
# The official game (dusk-client's with Dusk's own parts, docs/layers.md) is what players
# get, under the game's name.
cp -f "$bin/dusk-official" "$bin/dusk-client"
cp wasm-std/dusk-wasm-std.wasm "$bin/dusk-wasm-std.wasm"

set -- "$bin/dusk-client" "$bin/dusk-ctl" "$bin/dusk-prepare" "$bin/dusk-server"
python3 tools/check_imports.py --musl "$@"
python3 tools/check_cpu_baseline.py "$@"

# Even --help must never touch real player data.
export DUSK_HOME="$(mktemp -d)"
export DUSK_LAUNCHER_HOME="$(mktemp -d)"
export XDG_DATA_HOME="$(mktemp -d)"
export XDG_CONFIG_HOME="$(mktemp -d)"
export DUSK_LAUNCHER_NO_SELF_UPDATE=1 DUSK_NO_AUDIO=1
"$bin/dusk-client" --help > "$DUSK_HOME/client-help"
grep -q -- '--resources' "$DUSK_HOME/client-help"
"$bin/dusk-ctl" --help > /dev/null
"$bin/dusk-prepare" --help > "$DUSK_HOME/prepare-help"
grep -q -- '--minecraft-dir' "$DUSK_HOME/prepare-help"
for binary in dusk-prepare dusk-server; do
  test "$("$bin/$binary" --version)" = "$binary $DUSK_VERSION"
done

cargo run --locked --target "$target" -p xtask -- package \
  "$bin/dusk-client" dist/dusk-linux-musl-x86_64
tar -C dist -czf dist/dusk-linux-musl-x86_64.tar.gz dusk-linux-musl-x86_64
