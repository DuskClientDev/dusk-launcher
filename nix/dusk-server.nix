# dusk-server: server.toml, the CLI and the supervisor. It finds the game beside itself, so the
# engine is linked into the same bin/ (crates/dusk-server/src/engine.rs `program_in`).
{
  lib,
  rustPlatform,
  pkg-config,
  callPackage,
  dusk-engine,
  version,
}:
rustPlatform.buildRustPackage {
  pname = "dusk-server";
  inherit version;
  src = callPackage ./source.nix { };
  cargoLock.lockFile = ../Cargo.lock;

  cargoBuildFlags = [
    "--package=dusk-server"
    "--bin=dusk-server"
  ];

  nativeBuildInputs = [ pkg-config ];

  doCheck = false;

  postInstall = ''
    ln -s ${lib.getExe dusk-engine} $out/bin/dusk-engine
  '';

  passthru.engine = dusk-engine;

  meta = {
    description = "Host a Minecraft: Java Edition 26.3 server with Dusk, the game rewritten in Rust";
    longDescription = ''
      Holds none of Mojang's files: the server reads the game files you prepare from your own copy of
      Minecraft 26.3 with dusk-prepare (docs/hosting.md).
    '';
    homepage = "https://duskclientdev.github.io/dusk-launcher";
    license = lib.licenses.lgpl3Plus;
    mainProgram = "dusk-server";
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
  };
}
