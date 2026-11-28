#!/usr/bin/env bash
# Shared helpers for the local prod stack scripts (prod.sh, backup.sh, restore.sh, restore-drill.sh).
# Source it; do not run it.
# shellcheck shell=bash

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROD_COMPOSE_FILE="$ROOT/infra/docker-compose.prod.yml"
SECRETS_DIR="$ROOT/infra/prod/secrets"
BACKUP_DIR="${BACKUP_DIR:-$ROOT/infra/prod/backups}"
export COMPOSE_PROJECT_NAME="${COMPOSE_PROJECT_NAME:-clearspeak-prod}"

log() { printf '==> %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "$1 not found. $2"; }

need_docker() {
  need docker "Install Docker Desktop."
  docker info >/dev/null 2>&1 || die "Docker daemon is not running. Start Docker Desktop."
}

pcompose() { docker compose -f "$PROD_COMPOSE_FILE" "$@"; }

# Read one KEY from a secrets file without printing anything else.
secret_get() { # file key
  grep -E "^$2=" "$SECRETS_DIR/$1" | head -1 | cut -d= -f2-
}

# Run psql inside the postgres container as the app role (no password prompt: local socket).
pg_exec() { # args passed to psql
  # shellcheck disable=SC2016  # $POSTGRES_USER expands inside the container on purpose
  pcompose exec -T postgres sh -c 'exec psql -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" "$@"' sh "$@"
}

# The compose network name for the running project.
prod_network() { printf '%s_default' "$COMPOSE_PROJECT_NAME"; }
