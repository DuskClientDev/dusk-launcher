# dusk-prepare: builds the game files Dusk reads from the player's own Minecraft 26.3 and the
# server jar they downloaded themselves. Nothing of Mojang's is fetched or packaged here.
#
# It works in a "root": research-lock.json (the pinned jars' hashes), the exporters' Java sources it
# compiles against those jars, and a writable .local/ for its scratch files. The store is read-only, so
# the package keeps that root in share/dusk/prepare and bin/dusk-prepare (dusk-prepare.sh)
# copies it somewhere writable unless --root is given. The exporters need a JDK of the pinned Java
# version (25): the default JAVA_HOME.
{
  lib,
  stdenv,
  rustPlatform,
  callPackage,
  coreutils,
  jdk25_headless,
  version,
}:
rustPlatform.buildRustPackage {
  pname = "dusk-prepare";
  inherit version;
  src = callPackage ./source.nix { };
  cargoLock.lockFile = ../Cargo.lock;

  cargoBuildFlags = [
    "--package=dusk-prepare"
    "--bin=dusk-prepare"
  ];

  doCheck = false;

  postInstall = ''
    root=$out/share/dusk/prepare
    install -Dm444 research-lock.json -t $root
    install -Dm444 crates/dusk-prepare/src/exporters.rs -t $root/crates/dusk-prepare/src
    mkdir -p $root/mods/dusk/src/test
    cp -r mods/dusk/src/test/java $root/mods/dusk/src/test/

    mkdir -p $out/libexec
    mv $out/bin/dusk-prepare $out/libexec/dusk-prepare
    substitute ${./dusk-prepare.sh} $out/bin/dusk-prepare \
      --subst-var out \
      --subst-var-by shell ${stdenv.shell} \
      --subst-var-by coreutils ${coreutils} \
      --subst-var-by java ${jdk25_headless}
    chmod +x $out/bin/dusk-prepare
  '';

  passthru.java = jdk25_headless;

  meta = {
    description = "Prepare Dusk's game files from your own copy of Minecraft: Java Edition 26.3";
    homepage = "https://duskclientdev.github.io/dusk-launcher";
    license = lib.licenses.lgpl3Plus;
    mainProgram = "dusk-prepare";
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
  };
}
