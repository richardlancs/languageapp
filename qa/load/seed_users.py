#!/usr/bin/env python3
"""Create load-test learners directly in the prod stack's Postgres (stdlib only).

The gateway rate-limits registration to 10 per hour per client IP, so 250 learners cannot register
through the API. This clones one registered learner's password hash, profile and consents into N
users and inserts a live session per user (token stored as SHA-256, exactly like the gateway). The
bearer tokens are written to --out as JSON for k6. Test data only: the emails are
load-<n>@example.invalid.

    python3 -I qa/load/seed_users.py --count 250 --out qa/load/out/tokens.json [--template-hash HASH]

Needs `docker compose` access to infra/docker-compose.prod.yml (it pipes SQL into psql in the container).
"""
import argparse
import hashlib
import json
import pathlib
import secrets
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
COMPOSE = ["docker", "compose", "-f", str(ROOT / "infra/docker-compose.prod.yml")]


def psql(sql):
    out = subprocess.run(
        COMPOSE + ["exec", "-T", "postgres", "sh", "-c", 'exec psql -v ON_ERROR_STOP=1 -At -U "$POSTGRES_USER" "$POSTGRES_DB"'],
        input=sql, text=True, capture_output=True)
    if out.returncode != 0:
        sys.exit(out.stderr)
    return out.stdout


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--count", type=int, default=250)
    ap.add_argument("--out", required=True)
    ap.add_argument("--password-hash", help="argon2 hash to give every user (default: copy from any existing user)")
    a = ap.parse_args()

    ph = a.password_hash or psql("SELECT password_hash FROM users WHERE password_hash IS NOT NULL LIMIT 1;").strip()
    if not ph:
        sys.exit("no template password hash: register one user through the API first (or pass --password-hash)")
    psql("DELETE FROM users WHERE email LIKE 'load-%@example.invalid';")

    tokens, rows_users, rows_sessions = [], [], []
    for n in range(a.count):
        tok = secrets.token_urlsafe(32)
        csrf = secrets.token_urlsafe(32)
        tokens.append({"n": n, "token": tok})
        email = f"load-{n}@example.invalid"
        rows_users.append(f"('{email}')")
        rows_sessions.append((email, hashlib.sha256(tok.encode()).hexdigest(), hashlib.sha256(csrf.encode()).hexdigest()))

    sql = ["BEGIN;"]
    sql.append("INSERT INTO users (email, password_hash, country_code, age_confirmed_at) SELECT e, '%s', 'US', now() FROM (VALUES %s) v(e);" % (ph.replace("'", "''"), ",".join(rows_users)))
    sql.append("INSERT INTO user_profiles (user_id, display_name, l1, target_accent) SELECT id, 'load', 'zh', 'us' FROM users WHERE email LIKE 'load-%@example.invalid';")
    sql.append("INSERT INTO consents (user_id, consent_type, policy_version) SELECT u.id, t, '2026-11-01' FROM users u, (VALUES ('terms_of_service'),('privacy_policy'),('audio_processing')) c(t) WHERE u.email LIKE 'load-%@example.invalid';")
    vals = ",".join(f"('{e}', decode('{t}','hex'), decode('{c}','hex'))" for e, t, c in rows_sessions)
    sql.append("INSERT INTO auth_sessions (user_id, token_hash, csrf_hash, expires_at) SELECT u.id, v.t, v.c, now() + interval '1 day' FROM (VALUES %s) v(e, t, c) JOIN users u ON u.email = v.e;" % vals)
    sql.append("COMMIT;")
    psql("\n".join(sql))
    out = pathlib.Path(a.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(tokens))
    out.chmod(0o600)
    print(f"seeded {a.count} learners; tokens in {out}")


if __name__ == "__main__":
    main()
