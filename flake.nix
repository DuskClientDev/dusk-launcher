{
  description = "Dusk: Minecraft Java Edition 26.3 rewritten in Rust";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      linuxSystems = [ "x86_64-linux" "aarch64-linux" ];
      systems = linuxSystems ++ [ "aarch64-darwin" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      forLinuxSystems = f: nixpkgs.lib.genAttrs linuxSystems (system: f nixpkgs.legacyPackages.${system});

      version = "0-unstable-${builtins.substring 0 8 (self.lastModifiedDate or "19700101")}";
      gamePackages = pkgs:
        let
          call = pkgs.lib.callPackageWith (pkgs // packages // { inherit version; });
          packages = {
            dusk-engine = call ./nix/dusk-engine.nix { };
            dusk-server = call ./nix/dusk-server.nix { };
            dusk-prepare = call ./nix/dusk-prepare.nix { };
            dusk-client = call ./nix/dusk-client.nix { };
          };
        in packages;
    in {
      packages = forAllSystems (pkgs: gamePackages pkgs // nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux (
        let
          version = "0.2.0";
          pname = "dusk-launcher";

          unwrapped = pkgs.rustPlatform.buildRustPackage {
            pname = "${pname}-unwrapped";
            inherit version;

            src = self;
            cargoRoot = "launcher";
            buildAndTestSubdir = "launcher";
            cargoLock = {
              lockFile = ./launcher/Cargo.lock;
            };

            nativeBuildInputs = with pkgs; [
              pkg-config
            ];

            buildInputs = with pkgs; [
              libxkbcommon
              wayland
              libx11
              libxcb
              fontconfig
              vulkan-loader
              alsa-lib
              udev
            ];

            doCheck = false;
          };

          desktopItem = pkgs.makeDesktopItem {
            name = pname;
            desktopName = "Dusk";
            genericName = "Game launcher";
            comment = "Install, prepare and play Dusk, Minecraft: Java Edition rewritten in Rust";
            exec = pname;
            icon = "dusk";
            categories = [ "Game" ];
            startupWMClass = "dusk-launcher";
          };

          duskLauncher = pkgs.buildFHSEnv {
            inherit pname version;

            targetPkgs = pkgs: with pkgs; [
              vulkan-loader
              libglvnd
              wayland
              libxkbcommon
              libx11
              libxcb
              libxcursor
              libxext
              libxi
              libxrandr
              libxrender
              libxxf86vm

              udev
              udev.dev
              alsa-lib
              alsa-lib.dev

              fontconfig
              freetype
              dbus
              xdg-utils
              procps

              zlib
              libxtst

              gamemode

              gcc
              glibc.dev
              pkg-config
            ];

            runScript = "${unwrapped}/bin/dusk-launcher";

            profile = ''
              export DUSK_LAUNCHER_NO_SELF_UPDATE=1
              export DUSK_LAUNCHER_DESKTOP_EXEC="''${DUSK_LAUNCHER_DESKTOP_EXEC:-${pname}}"
              export PKG_CONFIG_PATH="/usr/lib/pkgconfig:/usr/share/pkgconfig:''${PKG_CONFIG_PATH:-}"
            '';

            extraInstallCommands = ''
              install -Dm444 ${desktopItem}/share/applications/${pname}.desktop -t $out/share/applications
              if [ -d ${./packaging/icons/hicolor} ]; then
                mkdir -p $out/share/icons/hicolor
                cp -r ${./packaging/icons/hicolor}/. $out/share/icons/hicolor/
              fi
            '';

            passthru = { inherit unwrapped; };

            meta = with pkgs.lib; {
              description = "Launcher for Dusk, Minecraft: Java Edition rewritten in Rust";
              homepage = "https://duskclientdev.github.io/dusk-launcher";
              license = licenses.lgpl3Plus;
              platforms = [ "x86_64-linux" "aarch64-linux" ];
              mainProgram = pname;
            };
          };
        in {
          dusk-launcher = duskLauncher;
          default = duskLauncher;
        })
      );

      overlays.default = final: prev: {
        dusk-launcher = self.packages.${final.stdenv.hostPlatform.system}.dusk-launcher;
      } // gamePackages final;

      nixosModules = {
        dusk-server = import ./nix/module.nix { inherit self; };
        default = self.nixosModules.dusk-server;
      };

      checks = forAllSystems (pkgs: {
        inherit (self.packages.${pkgs.stdenv.hostPlatform.system}) dusk-server dusk-prepare;
      } // nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
        nixos-module = pkgs.testers.runNixOSTest (import ./nix/tests/server.nix { inherit self; });
      });

      devShells = forLinuxSystems (pkgs: {
        default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            coreutils
            findutils
            gnused
            gnugrep
            pkg-config
            rustc
            cargo
            clang
            mold
            python3
          ];
          buildInputs = with pkgs; [
            libxkbcommon
            wayland
            vulkan-loader
            fontconfig
            freetype
            alsa-lib
            openssl
            udev
            libx11
            libxcursor
            libxrandr
            libxi
          ];
          LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (with pkgs; [
            libxkbcommon
            wayland
            vulkan-loader
            fontconfig
            freetype
            alsa-lib
            udev
            libx11
            libxcursor
            libxrandr
            libxi
          ]);
        };
      });
    };
}
