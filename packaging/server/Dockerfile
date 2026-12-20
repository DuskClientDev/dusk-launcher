# dusk-server in a container (docs/server.md, section 3). Build context: the repository root:
#   docker build -f packaging/server/Dockerfile -t dusk-server .
#
# The image holds none of Minecraft's files. Prepare them on the host from your own Minecraft 26.4
# (dusk-prepare --prepare, see packaging/PLAY.txt) and mount the folder it writes, read-only:
#   docker run -d --name dusk -p 25565:25565 --stop-timeout 180 \
#     -v dusk-data:/data \
#     -v /path/to/.local/dusk-client/26.4.1:/opt/dusk/.local/dusk-client/26.4.1:ro \
#     -e DUSK_EULA=true -e DUSK_WHITELIST=true -e DUSK_PLAYERS=Alex,Steve -e DUSK_OP=Alex \
#     dusk-server
#
# DUSK_EULA=true accepts the Minecraft EULA (https://aka.ms/MinecraftEULA) for this server. The first
# start writes /data/server.toml from DUSK_* (EULA, WORLD, SEED, PORT, WHITELIST, PLAYERS, OP); later
# starts use the file. Manage it with `docker exec dusk dusk-server status|cmd|backup|logs ...`.
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
# Optional override for builds from a gitless source archive; git clones resolve HEAD from .git.
ARG DUSK_GAME_BUILD_ID
# The server build of the game (no sound, no controllers: it needs neither ALSA nor udev) as dusk-engine.
RUN cargo build --release --locked -p dusk-game --no-default-features --bin dusk-client \
    && cargo build --release --locked -p dusk-server --bin dusk-server \
    && mkdir /out && cp target/release/dusk-client /out/dusk-engine && cp target/release/dusk-server /out/

FROM debian:bookworm-slim
RUN useradd --system --home-dir /data --shell /usr/sbin/nologin dusk \
    && mkdir -p /data /opt/dusk/.local/dusk-client \
    && chown dusk:dusk /data
COPY --from=build /out/ /opt/dusk/
ENV PATH=/opt/dusk:$PATH \
    DUSK_NO_AUDIO=1
WORKDIR /data
VOLUME /data
EXPOSE 25565
USER dusk
# SIGTERM makes dusk-server stop the game cleanly (it saves first): give it --stop-timeout 180.
CMD ["sh", "-c", "test -f server.toml || dusk-server init --yes || exit 1; exec dusk-server run"]
