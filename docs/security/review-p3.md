# Security review, Phase 3 (P3-SEC-1)

**Date:** 2026-11-28 · **Reviewer:** security agent (Claude) · **Branch:** `phase3/security` · **Status:** no open critical or high findings; 7 open medium findings, all outside the `crates/dsar` code this branch owns (change requests), plus lows.
Nothing here replaces the external penetration test ([pentest-scope.md](pentest-scope.md)) or counsel's review.

## 1. Method

- Threat model: [threat-model.md](threat-model.md) (STRIDE over the architecture).
- Manual review of: auth and sessions (`crates/core/src/auth.rs`, `security.rs`, `api-gateway/src/auth.rs`, OIDC flow), CSRF and CORS (`app.rs`), WebSocket hub (`ws.rs`), upload path (`core/src/attempts.rs`, `validate.rs`, blobstore `head`), scoring gRPC secret (`scoring/src/service.rs`), retention sweeper, billing webhook verification and handlers (`origin/phase3/billing`, `crates/billing/src/webhook.rs`, `service.rs`), and the streaming and conversation endpoints **as designed** in `docs/phase3-plan.md` (items 4, 6, 10; `phase3/streaming` has no code yet).
- Tooling (outputs in section 2): `cargo deny check`, `cargo audit` (installed with `cargo install cargo-audit`), `pnpm audit`, clippy restriction lints (`unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `arithmetic_side_effects`) over gateway and core, grep for string-built SQL, secrets and `unsafe`. Semgrep is not installed (not downloaded; install is a person's call), so clippy and grep stand in.
- DSAR: automated end-to-end tests (section 4).

## 2. Tool results

| Tool | Result |
|---|---|
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` (about 20 duplicate-version warnings: `base64`, `hmac`, `sha2`, `reqwest`, `syn`, ...; not security issues). |
| `cargo audit` (479 crates) | 2 advisories, both **not compiled**: `rsa 0.9.10` RUSTSEC-2023-0071 (Marvin timing attack) and `libsqlite3-sys 0.30.1` RUSTSEC-2026-0459 appear in `Cargo.lock` only because `sqlx-macros-core` lists every driver; `cargo tree -i rsa` and `-i libsqlite3-sys` print nothing, i.e. they are not in the build graph. 1 warning: `unsafe-libyaml` unmaintained (via `serde_yaml 0.9`, parses only our own trusted YAML). See F-15. |
| `pnpm audit` (`web/app`) | 4 advisories (2 high: `lodash` code injection via `_.template`, `@faker-js/faker` `helpers.fake`; 2 moderate: `lodash`, `uuid`). All reached only through `@stoplight/prism-cli` (the dev mock server). `pnpm audit --prod`: "No known vulnerabilities found". See F-14. |
| clippy restriction lints (gateway + core, lib only) | 136 arithmetic, 84 indexing, 14 slicing, 1 `expect` warnings. Informational: no `unwrap`/`panic` in request paths. Indexing and slicing sites are in scoring math and parsers and should be fuzzed (pen-test scope). |
| grep SQL built with `format!` | None outside `crates/dsar` (which interpolates only constant table names from `EXPORT_TABLES` and `DELETE_ORDER`). |
| grep secrets, `unsafe` | No live keys, private keys or hard-coded passwords; no `unsafe` (workspace `forbid`). `.env` is git-ignored. |

## 3. Findings

Severity: Critical, High, Medium, Low, Info. "Owner" = who has to change code (this branch edits only `crates/dsar`, `docs/security/`, `qa/security/`, migration 12).

| ID | Sev | Status | Finding | Fix | Owner |
|---|---|---|---|---|---|
| F-01 | Medium | **Fixed** | Phase 3 tables (conversations, turns, free speech, reports, goals, billing) could be missed by export and erase. | `EXPORT_TABLES`, `DELETE_ORDER`, `ANONYMISE_TABLES`; `tests/live_schema.rs` fails if any table with `user_id`, `attempt_id`, `conversation_id` or an FK to users/attempts/conversations is uncovered; `qa/security/check_dsar_coverage.py` checks any branch's migrations (passes on all 10 sibling worktrees). | security |
| F-02 | Medium | Open | `SCORING_SHARED_SECRET` is optional (warning only) and gRPC is plaintext. Anyone who reaches the port can score any audio key the scorer can read (blob source). Safe on loopback; unsafe on any shared network. | Scoring refuses to start when the bind address is not loopback and no secret is set; mTLS or a private network for production; rotate the secret per environment. | scoring/ops |
| F-03 | Medium | Open | WS: no cap on connections per user, no inbound message rate limit, no idle timeout (only a 60 s session recheck). A single account can open thousands of sockets and tasks. | Per-user connection cap (for example 5), token bucket on inbound frames, idle and pong timeout, reject new connections when the process is over budget. | streaming |
| F-04 | Medium | Open (design) | Streaming design checks for P3-BE-2: (a) binary frames are `u32` seq + up to 64 KiB, but `max_message_size` is 64 KiB, so full frames are refused; (b) `stream.start` must verify the caller owns `attempt_id` and `conversation_id` and pass the entitlement check before reading audio; (c) seq must be strictly increasing (close on gap or duplicate); (d) enforce 90 s of decoded audio and a byte cap, not only the client's `last_seq`; (e) cap decoder output (Opus/AAC bombs); (f) one stream per connection. | Raise the limit to 64 KiB + 4 + margin; implement (b) to (f) with tests. | streaming |
| F-05 | Low | **Fixed** | Cancelling a deletion could fail with a database error if the email was registered again during the grace period (live-email unique index ignores `deleted_at`). | `cancel` maps the unique violation to `InvalidState` and rolls back; test `cancel_fails_cleanly_if_the_email_was_registered_again`. Product question: should an address pending deletion stay reserved? Recommend yes (backend change request). | security (done) / backend |
| F-06 | Low | Open | Billing webhook route: ensure it has its own small body limit (for example 256 KiB), no cookie/CSRF extractor, no CORS, and answers 400 on any signature failure without detail. HMAC, 300 s tolerance, constant-time compare and event-id dedupe are correct in `webhook.rs`. | Wire in the gateway with those properties; add a test that a valid signature over a modified body is refused. | billing/streaming |
| F-07 | Medium | Mitigated in library, open until wired | DSAR delete removes local billing rows but the Stripe customer and an active subscription would remain (billing continues, provider keeps data). | `clearspeak_dsar::ProviderEraser` is called before any local row is deleted, with the customer ids; the gateway must implement it (cancel subscription, delete customer, treat "already gone" as success). Test: `payment_provider_is_told_to_erase_the_customer_before_rows_go`. | billing/gateway |
| F-08 | Medium | Open | `POST /v1/me/dsar` for `export` has no re-authentication in the contract (only `delete` takes a password). A stolen session could pull every recording and the profile in one archive. | Require password or a fresh OAuth login for export too; email the learner when an export is requested and when a deletion is scheduled. | gateway |
| F-09 | Medium | Open (prod only) | Rate limits are in-process and key on the peer IP; behind a reverse proxy all clients share one key (or a spoofable header would be trusted later). | Trusted-proxy configuration (use the proxy's client IP only from a configured proxy), Redis-backed limiter when more than one gateway runs. | ops/backend |
| F-10 | Low | Accepted | `POST /auth/register` returns `email_taken`, so emails can be enumerated (rate limited). | Accept for launch (UX), or switch to emailed confirmation later. | backend |
| F-11 | Low | Open | Presigned PUT cannot cap object size; an uploaded-but-never-completed object lives until the sweeper runs. | Bucket policy or lifecycle rule for `audio/` objects with no matching attempt after 24 h; S3 POST policy with `content-length-range` when moving off presigned PUT. | backend/ops |
| F-12 | Medium | Open | The API sets only `X-Content-Type-Options`. No HSTS, CSP, `Referrer-Policy`, `X-Frame-Options`/`frame-ancestors`, `Permissions-Policy` (microphone should be allowed for self only) on the web app or marketing site. Partner, coach and report text must be rendered as text, never as HTML. | Set these at the edge for web and site (CSP with no inline script, `microphone=(self)`); add an e2e check; confirm no `dangerouslySetInnerHTML` on model output. | ops/web |
| F-13 | Low | Open | One database role for gateway and workers. | Separate roles: workers (retention, DSAR) with delete rights, gateway without `DELETE` on consents, read-only role for reporting. | ops |
| F-14 | Low | Accepted | `pnpm audit` high advisories in `@stoplight/prism-cli` transitive deps (dev mock only, not shipped). | Track upstream; keep Prism out of production images (`pnpm audit --prod` is clean). | web |
| F-15 | Info | Accepted | `cargo audit`: `rsa`, `libsqlite3-sys` lockfile-only; `unsafe-libyaml` unmaintained. | Add them to an audit ignore list with this justification; replace `serde_yaml` when a maintained fork is chosen. | backend |
| F-16 | Low | Accepted | Per-account login lockout lets an attacker slow a victim's logins. | Accept (short window); add CAPTCHA only if abused. | backend |
| F-17 | Low | Open | A learner pending deletion signing in via OAuth hits the unique `oauth_identities` constraint (identity row still exists, account hidden). | Return a clear "account scheduled for deletion; cancel to continue" response. | backend |
| F-18 | Medium | **Fixed** | `event_outbox.payload` holds `user_id` and was not covered by FK cascades. | Deleted by `payload->>'user_id'` (`PAYLOAD_TABLES`); the verification query counts it; test checks it. | security |
| F-19 | Low | Open | Training-corpus purge needs an implementation of `CorpusPurger` once `training_export_items` exists. | Owner of the training export job implements it and passes it to `DsarService::with_corpus_purger`. | ml/backend |
| F-20 | Low | Accepted | Export archive is built in memory (limit just under 4 GiB, no ZIP64). | Fine for this volume; stream to a temp file if exports routinely exceed 500 MiB. | security |
| F-21 | Info | Accepted | `/_dev/blobs/{token}` exists only when the in-memory blob store is configured. | Make sure production config cannot select it (ops checklist). | ops |

### Open by severity

| Severity | Open | Fixed | Accepted |
|---|---|---|---|
| Critical | 0 | 0 | 0 |
| High | 0 | 0 | 0 |
| Medium | 7 (F-02, F-03, F-04, F-07, F-08, F-09, F-12) | 2 (F-01, F-18) | 0 |
| Low | 5 (F-06, F-11, F-13, F-17, F-19) | 1 (F-05) | 4 (F-10, F-14, F-16, F-20) |
| Info | 0 | 0 | 2 (F-15, F-21) |

F-02, F-03 and F-04 would be **High** if the stream endpoint or scoring port were exposed to the internet as built; they gate public beta, not local development.

## 4. DSAR verification

Tests: `cargo test -p clearspeak-dsar` against Postgres `cs3_security` and an in-memory blob store (`crates/dsar/tests/`), also run against a scratch database migrated with every Phase 3 branch's migrations.

| Check | Test |
|---|---|
| Export zip contains every table (Phase 1 to 3), audio (normalised and original), conversation audio, manifest with counts; no password, token or CSRF hashes, no archive key; nothing of another learner | `export_contains_everything_and_nothing_else` |
| Export is owner-only; link valid 24 h; download URL is a 5-minute presign; expired export refused even before the sweeper; archive deleted at expiry | same + `expired_link_is_refused_even_before_the_sweeper_runs` |
| Delete: grace period respected, account blocked and sessions revoked at request, objects deleted then verified with `head`, rows deleted in one transaction with the verification query inside it, tombstone (salted hash, consent evidence without identifiers), other learner untouched, idempotent re-run | `delete_end_to_end_with_verification` |
| Cancel restores the account, worker skips it; cancel by a non-owner is `NotFound` | `cancel_restores_the_account_and_the_worker_skips_it` |
| Failure mid-way retried with backoff, no partial row loss | `failed_delete_is_retried_with_backoff_and_then_completes`, `partially_applied_delete_resumes` |
| Two workers never run one job twice | `two_workers_do_not_run_one_job_twice` |
| `dsar.completed` delivered at least once; user id removed from job rows only after delivery | `completion_event_is_retried_and_user_id_scrubbed_only_after_delivery` |
| Payment provider erasure port called before local rows go | `payment_provider_is_told_to_erase_the_customer_before_rows_go` |
| Schema coverage (fails when a table with learner data is missing from the lists) | `tests/live_schema.rs`, `qa/security/check_dsar_coverage.py` |

Design decisions (recorded for counsel):
- `billing_events` is **anonymised** (`user_id` set to NULL), not deleted: its primary key `provider_event_id` is the webhook replay ledger, deleting it would let a replayed Stripe event be applied again, and after anonymisation the row holds only an event id, type and timestamp. Subscriptions, customers and usage rows are deleted. Stripe's own retention of invoices and tax records is the provider's legal duty (counsel to confirm).
- Consent evidence is kept pseudonymised on the job row (type, policy version, timestamps, source), with no user id or email. Counsel decides the retention period.
- `dsar_jobs` has no foreign key to `users` on purpose; its `user_id` is cleared after the event is delivered.
- Backups age out per the retention policy (35 days); restores must replay the erasure log (see [dsar-runbook.md](dsar-runbook.md)).
