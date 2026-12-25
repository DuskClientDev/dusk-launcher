# Nix and NixOS

The repository is a flake (`flake.nix`, and the game's packages in `nix/`). It builds Dusk from source with nixpkgs'
`rustPlatform` and holds none of Mojang's files: the game files still come from `dusk-prepare` and your own
copy of Minecraft 26.4.1, as everywhere else ([hosting.md](hosting.md), step 2).

| Package | What | Systems |
|---|---|---|
| `dusk-server` | `dusk-server`, with `dusk-engine` (the game without sound or controllers) beside it | Linux, macOS (Apple Silicon) |
| `dusk-engine` | The server build of the game alone | Linux, macOS |
| `dusk-prepare` | `dusk-prepare`, with a JDK 25 for the exporters it compiles | Linux, macOS |
| `dusk-client` | The game and `dusk-ctl` | Linux, macOS |
| `dusk-launcher` | The launcher in an FHS environment (it builds native mods with Cargo) | Linux |

```sh
nix run github:DuskClientDev/dusk-launcher#dusk-server -- --version
nix profile install github:DuskClientDev/dusk-launcher#dusk-server
```

`overlays.default` adds them to `pkgs`; on Linux, `nix develop` gives the build environment of the workspace.

## Preparing the game files

`dusk-prepare` works in a writable folder (its pinned hashes, the exporters' sources, scratch files). The
Nix wrapper copies one to `$DUSK_PREPARE_ROOT`, by default `~/.local/share/dusk-nix/prepare`, unless you
pass `--root`. Write the files where you want them with `--output`:

```sh
dusk-prepare --prepare --server-jar ~/Downloads/server.jar --output ~/dusk/26.4.1
```

## A server on NixOS: `services.dusk-server`

```nix
{
  inputs.dusk.url = "github:DuskClientDev/dusk-launcher";

  outputs = { nixpkgs, dusk, ... }: {
    nixosConfigurations.box = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        dusk.nixosModules.dusk-server
        {
          services.dusk-server = {
            enable = true;
            eula = true;                      # you agree to https://aka.ms/MinecraftEULA
            openFirewall = true;              # port 25565 by default
            resources = "/srv/dusk/26.4.1";  # the folder dusk-prepare wrote, copied here
            init = { world = "survival"; players = [ "Alex" ]; op = "Alex"; };
            settings = { "world.difficulty" = "hard"; "server.max_players" = 10; };
          };
        }
      ];
    };
  };
}
```

- The server folder is `/var/lib/dusk-server` (`dataDir`), owned by the `dusk-server` user. The first
  start writes `server.toml` from `init`, as `dusk-server init` would. Every start then sets `port`,
  `resources` and `settings` with `dusk-server config set`, which checks them and keeps the rest of the
  file: the settings you don't name stay yours to edit.
- Give paths as strings, not Nix paths: a Nix path would copy the game files into the world-readable store.
- The service runs `dusk-server run` and stops it with SIGTERM, which saves the world first. Manage it as
  that user: `sudo -u dusk-server dusk-server --dir /var/lib/dusk-server status` (or `cmd`, `logs`,
  `backup`...).
- Nix decides the release: the update check is off (`DUSK_NO_UPDATE_CHECK=1`) and `dusk-server update`
  refuses, since this isn't an install.sh install.
- The unit is hardened (read-only system, no home folders, no capabilities, its own `/tmp` and devices). A
  `resources` folder under `/home` isn't visible to it: keep it elsewhere, such as `/srv`.

### Preparing on the server

Instead of `resources`, `prepare` runs `dusk-prepare` before the server starts, from files you put on the
machine yourself: the 26.4.1 `server.jar` and a copy of the official launcher's game folder with 26.4.1 played
once (`versions/26.4.1`, `libraries`, `assets`), readable by the `dusk-server` user.

```nix
services.dusk-server.prepare = {
  enable = true;
  serverJar = "/srv/dusk/server.jar";
  minecraftDir = "/srv/dusk/minecraft";
};
```

It writes `/var/lib/dusk-server/game-files`, and runs again only when the `dusk-prepare` package or
those paths change. The `dusk-server-prepare` unit has no network at all: nothing is ever downloaded.
