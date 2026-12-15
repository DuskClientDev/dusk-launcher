# The Play with friends relay, for anyone to run (docs/play-with-friends.md, "Running your own relay").
# Build context: the repository root (the workspace's manifests and lockfile):
#   docker build -f crates/dusk-relay/Dockerfile -t dusk-relay .
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p dusk-relay \
    && cp target/release/dusk-relay /dusk-relay

FROM debian:bookworm-slim
COPY --from=build /dusk-relay /usr/local/bin/dusk-relay
ENV PORT=7000
EXPOSE 7000
USER nobody
CMD ["dusk-relay"]
