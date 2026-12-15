# Built from the repository root: docker build -f crates/dusk-telemetry-server/Dockerfile .
FROM rust:1-slim AS build
WORKDIR /src
# The root manifest only for the shared crate's workspace settings (edition, lints).
COPY Cargo.toml Cargo.toml
# Every crate the server's Cargo.lock builds from a path (tests/test_service_images.py checks the list).
COPY crates/dusk-addresses crates/dusk-addresses
COPY crates/dusk-bench crates/dusk-bench
COPY crates/dusk-core crates/dusk-core
COPY crates/dusk-guest-stack crates/dusk-guest-stack
COPY crates/dusk-hooks crates/dusk-hooks
COPY crates/dusk-perf-format crates/dusk-perf-format
COPY crates/dusk-platform crates/dusk-platform
COPY crates/dusk-simd crates/dusk-simd
COPY crates/dusk-system crates/dusk-system
COPY crates/dusk-telemetry crates/dusk-telemetry
COPY crates/dusk-telemetry-server crates/dusk-telemetry-server
COPY crates/dusk-threads crates/dusk-threads
RUN cargo build --release --locked --manifest-path crates/dusk-telemetry-server/Cargo.toml

FROM debian:stable-slim
COPY --from=build /src/crates/dusk-telemetry-server/target/release/dusk-telemetry-server /usr/local/bin/
# Behind Cloudflare (README "Hosting"): its edge sets CF-Connecting-IP to the client's address.
ENV DUSK_TELEMETRY_DB=/data/telemetry.sqlite3 DUSK_TELEMETRY_TRUST_PROXY=1 \
    DUSK_TELEMETRY_CLIENT_IP_HEADER=cf-connecting-ip
CMD ["dusk-telemetry-server"]
