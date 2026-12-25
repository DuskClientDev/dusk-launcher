# Install a local unsigned developer base

`developer-install` installs a game executable built from a trusted checkout. This is a separate
launcher installation command, not a native mod build route. It runs the checkout's packaging
code with your rights and requires `--trust-unsigned`.

Commit tracked changes and run the Cargo commands from the checkout root (`CHECKOUT`).
Build the game and companion programs, then generate the wasm standard library beside the game.
The packager needs it even if you only build native mods:

```sh
cargo build -p dusk-game -p dusk-prepare -p dusk-server
cargo build -p dusk-ctl --bin dusk-ctl
cargo run --locked -p cargo-dusk-mod -- wasm-std CHECKOUT/target/debug/dusk-wasm-std.wasm
```

For the `exporters/manifest.json` row below, install a **JDK** (not just a runtime) matching
`minecraft.java_major` in the checkout's `research-lock.json`. Set `JAVA_HOME` to that JDK.
Before `compile-exporters`, import the pinned jars into the same checkout with `--prepare`.
Use your own Minecraft installation and the matching server jar:

```sh
CHECKOUT/target/debug/dusk-prepare --prepare --root CHECKOUT --minecraft-dir GAME_DIR --server-jar SERVER_JAR
CHECKOUT/target/debug/dusk-prepare compile-exporters --root CHECKOUT
```

The install needs these files. The checkout's packager (`cargo run -p xtask -- package`, and
`package-server` for a server folder) checks them all before it writes anything, and names every
missing one in one message with the command that makes it. Its list is
`crates/dusk-mod-package/src/sdk/inputs.json`; a test keeps this table equal to it. In the
commands, `PROFILE` is the cargo flag of the profile the game program was built with (`--release`
for `target/release`, nothing for `target/debug`), `PROGRAM_FOLDER` its folder, and on Windows the
programs end in `.exe`:

<!-- required inputs: crates/dusk-mod-package/src/sdk/inputs.json, checked by a test -->
| File | Where | Needed by | How to make it |
|---|---|---|---|
| `dusk-ctl` | beside the game program | `package` | cargo build PROFILE -p dusk-ctl --bin dusk-ctl |
| `dusk-prepare` | beside the game program | `package`, `package-server` | cargo build PROFILE -p dusk-prepare |
| `dusk-server` | beside the game program | `package`, `package-server` | cargo build PROFILE -p dusk-server |
| `dusk-wasm-std.wasm` | beside the game program | `package`, `package-server` | cargo run --locked -p cargo-dusk-mod -- wasm-std PROGRAM_FOLDER/dusk-wasm-std.wasm |
| `exporters/manifest.json` | in the checkout | `package`, `package-server` | dusk-prepare compile-exporters --root CHECKOUT, then copy its server, client and manifest.json into CHECKOUT/exporters/ |
<!-- end of required inputs -->

If `compile-exporters` prints `CHECKOUT/exporters/`, the bundle is already in place. Otherwise
copy `server`, `client` and `manifest.json` from the printed folder into `CHECKOUT/exporters/`.
Replace the old directories rather than merging them: leftover classes won't match the manifest.

Then install:

```sh
dusk-launcher developer-install CHECKOUT --program CHECKOUT/target/debug/dusk-client --trust-unsigned
```

The command returns a `developer-…` tag. Select that exact tag, prepare its resources, and pin an
instance to it. Automatic updates do not replace a local unsigned base. Remove it with
`dusk-launcher remove DEVELOPER_TAG` when no instance needs it.

A native mod build needs the prebuilt [SDK](../../reference/sdk.md) of the base's exact commit. For a commit without a
published SDK, build it from the same checkout and name its folder; one folder holds one side:

```sh
python3 tools/prebuilt_game.py build SDK_FOLDER            # add --server for a dedicated server
DUSK_LAUNCHER_DEVELOPER_SDK=SDK_FOLDER dusk-launcher native-build MODS --version DEVELOPER_TAG --trust-native-code
```

The variable is read for developer bases only, and the folder is used where it is. It must be
that commit's build for this computer, side and the launcher's Rust, as a downloaded SDK must;
anything else is refused. Without it, the launcher uses the commit's SDK release when one is
published, and otherwise says the build has no mod tools. The native mod builder never compiles the checkout itself. For native mixins, the pinned
source must also be available for copying the target functions.
