# syntax=docker/dockerfile:1
# api-gateway image. Build context is the repo root:
#   docker build -f infra/docker/api-gateway.Dockerfile -t clearspeak/api-gateway .
# cargo-chef caches the dependency layer so source edits do not rebuild every crate.

FROM rust:1-trixie AS chef
RUN cargo install cargo-chef --locked
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
# FEATURES=kokoro builds the spoken conversation partner (Kokoro TTS over ONNX Runtime).
ARG FEATURES=""
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json -p clearspeak-api-gateway -p clearspeak-seed ${FEATURES:+--features "clearspeak-api-gateway/$FEATURES"}
COPY . .
RUN cargo build --release -p clearspeak-api-gateway --bin api-gateway ${FEATURES:+--features "$FEATURES"} \
 && cargo build --release -p clearspeak-seed
# With the kokoro feature, `ort` may ship ONNX Runtime as a shared object; collect it (see
# scoring.Dockerfile).
RUN mkdir -p /ort-libs \
 && find / -xdev \( -path /proc -o -path /sys \) -prune -o \
      -name 'libonnxruntime*.so*' \( -type f -o -type l \) -print 2>/dev/null \
    | while read -r f; do cp -L "$f" /ort-libs/ 2>/dev/null || true; done; \
    ls -la /ort-libs

FROM debian:trixie-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /app clearspeak
WORKDIR /app
COPY --from=builder /ort-libs/ /usr/local/lib/
RUN ldconfig
COPY --from=builder /app/target/release/api-gateway /usr/local/bin/api-gateway
COPY --from=builder /app/target/release/clearspeak-seed /usr/local/bin/clearspeak-seed
# Content (exercise bank, scenarios, feedback templates) is baked in so the published image
# works on its own; compose for dev/staging mounts the checkout's content/ over it.
COPY content/ /app/content/
USER clearspeak
ENV RUST_LOG=info \
    CONTENT_DIR=/app/content
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/api-gateway"]
