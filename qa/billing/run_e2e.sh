#!/usr/bin/env bash
# Billing end-to-end: Postgres cs3_billing + stripe/stripe-mock (Docker) + signed
# fixture webhooks. Test mode only; no Stripe account or keys involved.
set -euo pipefail
cd "$(dirname "$0")/../.."
export PATH="$HOME/.cargo/bin:$PATH"
NAME=cs3-stripe-mock
docker rm -f "$NAME" >/dev/null 2>&1 || true
docker run -d --name "$NAME" -p 127.0.0.1:12111:12111 stripe/stripe-mock >/dev/null
trap 'docker rm -f "$NAME" >/dev/null 2>&1 || true' EXIT
for _ in $(seq 1 30); do
  curl -fs -H 'Authorization: Bearer sk_test_x' http://127.0.0.1:12111/v1/customers >/dev/null && break
  sleep 1
done
psql -h localhost -U richardlan -d postgres -tc "SELECT 1 FROM pg_database WHERE datname='cs3_billing'" | grep -q 1 \
  || createdb -h localhost -U richardlan cs3_billing
BILLING_E2E_REQUIRED=1 cargo test -p clearspeak-billing "$@"
