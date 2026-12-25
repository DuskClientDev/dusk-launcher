# The game (dusk-client, with sound, controllers and Dusk's extras) and dusk-ctl, the tool
# that drives it (docs/agent-control.md). Start it with `dusk-client --resources DIR`, DIR being
# what dusk-prepare wrote.
{
  lib,
  stdenv,
  rustPlatform,
  pkg-config,
  callPackage,
  alsa-lib,
  udev,
  vulkan-loader,
  wayland,
  libxkbcommon,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  libxcb,
  version,
}:
let
  # wgpu and winit open these with dlopen, so the linker never records them.
  dlopened = [
    vulkan-loader
    wayland
    libxkbcommon
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
  ];
in
rustPlatform.buildRustPackage {
  pname = "dusk-client";
  inherit version;
  src = callPackage ./source.nix { };
  cargoLock.lockFile = ../Cargo.lock;

  cargoBuildFlags = [
    "--package=dusk-client"
    "--bin=dusk-client"
    "--package=dusk-client-lib"
    "--bin=dusk-ctl"
  ];

  nativeBuildInputs = [ pkg-config ];
  buildInputs = lib.optionals stdenv.hostPlatform.isLinux [
    alsa-lib
    udev
  ];

  doCheck = false;

  postFixup = lib.optionalString stdenv.hostPlatform.isLinux ''
    patchelf --add-rpath ${lib.makeLibraryPath dlopened} $out/bin/dusk-client
  '';

  meta = {
    description = "Dusk, Minecraft: Java Edition 26.3 rewritten in Rust, and dusk-ctl";
    homepage = "https://duskclientdev.github.io/dusk-launcher";
    license = lib.licenses.lgpl3Plus;
    mainProgram = "dusk-client";
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
  };
}
