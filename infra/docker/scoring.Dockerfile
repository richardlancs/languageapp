# syntax=docker/dockerfile:1
# scoring service image. Build context is the repo root:
#   docker build -f infra/docker/scoring.Dockerfile -t clearspeak/scoring .
# The model is NEVER baked in: mount the directory holding MODEL_PATH (and any .onnx.data
# sidecar) read-only. See infra/docker-compose.yml.

FROM rust:1-trixie AS chef
RUN cargo install cargo-chef --locked
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
# FEATURES=whisper builds real Whisper ASR for free speech (whisper.cpp needs cmake + clang).
ARG FEATURES=""
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake clang libclang-dev \
 && rm -rf /var/lib/apt/lists/*
# whisper.cpp defaults to GGML_NATIVE (tuned to the build machine's CPU). Published images are
# built on cloud runners and run on other CPUs (e.g. Apple chips under Docker Desktop), where
# that crashes with SIGILL, so build for the architecture's baseline instead. On amd64 keep
# AVX2/FMA/F16C (every x86-64 PC since about 2013); on arm64 the baseline includes NEON.
# whisper-rs-sys passes GGML_* environment variables through to cmake.
ARG TARGETARCH
ENV GGML_NATIVE=OFF
COPY --from=planner /app/recipe.json recipe.json
RUN if [ "$TARGETARCH" = "amd64" ]; then export GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON; fi; \
    cargo chef cook --release --recipe-path recipe.json -p clearspeak-scoring ${FEATURES:+--features "$FEATURES"}
COPY . .
RUN if [ "$TARGETARCH" = "amd64" ]; then export GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON; fi; \
    cargo build --release -p clearspeak-scoring --bin scoring ${FEATURES:+--features "$FEATURES"}
# The `ort` crate (download-binaries) fetches ONNX Runtime at build time. Depending on its
# linkage mode the library is either static (nothing to copy) or a shared object in the ort
# cache / target dir. Collect any libonnxruntime*.so* so the runtime stage can ship it.
RUN mkdir -p /ort-libs \
 && find / -xdev \( -path /proc -o -path /sys \) -prune -o \
      -name 'libonnxruntime*.so*' \( -type f -o -type l \) -print 2>/dev/null \
    | while read -r f; do cp -L "$f" /ort-libs/ 2>/dev/null || true; done; \
    ls -la /ort-libs

FROM debian:trixie-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates libstdc++6 libgomp1 \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /app clearspeak
WORKDIR /app
COPY --from=builder /ort-libs/ /usr/local/lib/
RUN set -eu; cd /usr/local/lib; \
    for f in libonnxruntime.so.*; do \
      [ -e "$f" ] || continue; \
      [ -e libonnxruntime.so ] || ln -s "$f" libonnxruntime.so; \
    done; \
    ldconfig
COPY --from=builder /app/target/release/scoring /usr/local/bin/scoring
# Default pronunciation-error classifier (config.rs DEFAULT_MDD_MODEL, relative to WORKDIR).
# Without it scoring falls back to the baseline, which has no golden verdicts for the self-test.
COPY ml/mdd/model/mdd-gbdt-v3.json /app/ml/mdd/model/mdd-gbdt-v3.json
USER clearspeak
# Only used when ort is built with load-dynamic; ignored when linked statically.
ENV ORT_DYLIB_PATH=/usr/local/lib/libonnxruntime.so \
    SCORING_GRPC_ADDR=0.0.0.0:50051 \
    RUST_LOG=info
EXPOSE 50051
ENTRYPOINT ["/usr/local/bin/scoring"]
