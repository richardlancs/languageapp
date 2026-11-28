# syntax=docker/dockerfile:1
# CI/load-test fake of the scoring gRPC service (qa/e2e/fake_scorer.py). The script and proto/ are
# mounted by compose (qa/load/compose.fake-scoring.yml), so this image holds only the Python deps.
FROM python:3.12-slim
RUN pip install --no-cache-dir "grpcio>=1.60,<2" "grpcio-tools>=1.60,<2" \
 && useradd --system --uid 10001 --home /app clearspeak \
 && apt-get update && apt-get install -y --no-install-recommends bash && rm -rf /var/lib/apt/lists/*
WORKDIR /app
USER clearspeak
EXPOSE 50051
