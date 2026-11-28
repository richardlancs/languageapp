# syntax=docker/dockerfile:1
# api-gateway image. Build context is the repo root:
#   docker build -f infra/docker/api-gateway.Dockerfile -t clearspeak/api-gateway .
# cargo-chef caches the dependency layer so source edits do not rebuild every crate.

FROM rust:1-bookworm AS chef
RUN cargo install cargo-chef --locked
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json -p clearspeak-api-gateway
COPY . .
RUN cargo build --release -p clearspeak-api-gateway --bin api-gateway

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /app clearspeak
WORKDIR /app
COPY --from=builder /app/target/release/api-gateway /usr/local/bin/api-gateway
# Content (exercise bank, L1 profiles) is mounted at /app/content by compose, not baked in.
USER clearspeak
ENV RUST_LOG=info
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/api-gateway"]
