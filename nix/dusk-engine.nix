# The server build of the game (`dusk-client --no-default-features`): the game without sound,
# controllers or Dusk's online extras, so it links neither ALSA nor udev. dusk-server runs it
# headless as `dusk-engine` (docs/hosting.md, packaging/server/Dockerfile).
{
  lib,
  rustPlatform,
  pkg-config,
  callPackage,
  version,
}:
rustPlatform.buildRustPackage {
  pname = "dusk-engine";
  inherit version;
  src = callPackage ./source.nix { };
  cargoLock.lockFile = ../Cargo.lock;

  cargoBuildFlags = [
    "--package=dusk-client"
    "--bin=dusk-client"
  ];
  buildNoDefaultFeatures = true;

  nativeBuildInputs = [ pkg-config ];

  # The game's tests read the prepared vanilla files in .local/, which a build never has.
  doCheck = false;

  postInstall = ''
    mv $out/bin/dusk-client $out/bin/dusk-engine
  '';

  meta = {
    description = "Dusk's headless game engine, run by dusk-server";
    homepage = "https://duskclientdev.github.io/dusk-launcher";
    license = lib.licenses.lgpl3Plus;
    mainProgram = "dusk-engine";
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
  };
}
