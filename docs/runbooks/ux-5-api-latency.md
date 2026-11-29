# P5-UX-5 API latency budget: findings

Scope: the first API call behind Today, Practice list, Progress, Reports, Session
summary and Pricing. The task text names `GET /v1/session/next` and a today summary;
in the API these are `GET /v1/sessions/{id}/next` and `GET /v1/progress/summary`.

## Findings per endpoint

| Screen | Endpoint | N+1? | Before | After |
| --- | --- | --- | --- | --- |
| Practice list | `GET /v1/items` | No. Item audio was already loaded with one `= ANY($1)` query. | items, audio (2) | unchanged (2); same cost for 3 or 33 items |
| Today (next item) | `GET /v1/sessions/{id}/next` | No. | session row, item, audio (3, sequential) | item and audio fetched together, so 2 sequential round trips |
| Today (summary) | `GET /v1/progress/summary` | No. 8 sequential round trips. | tz check, week numbers, practice days, today, 7-day days, profile, states, active session | tz check, then 5 reads at once; practice days and today merged into one query |
| Progress skills | `GET /v1/progress/skills` | No. | profile, states, daily history (3 sequential) | state and daily history read together |
| Progress activity | `GET /v1/progress/activity` | No. | tz check, days, practice days, today (4 sequential) | tz check, then days and streak together (streak is one query) |
| Reports | `GET /v1/reports/weekly` | No. One keyset query. | 1 | unchanged |
| Session summary | `POST /v1/sessions/{id}/end` | No. Summary is computed in memory by the engine; a replay returns the stored summary. | unchanged | unchanged |
| Pricing | `GET /v1/plans` | No. Served from the in-memory plan catalogue loaded at startup. | 0 queries | unchanged, now guarded |

JSON responses are unchanged; all existing gateway, core and store tests pass.

## What changed

- `crates/store/src/repo/activity.rs`: new `streak_inputs` returns today's date and
  the practice days in one query (replaces `today` plus `practice_days` on the request
  path; the old functions remain).
- `crates/core/src/progress.rs`: summary, skills and activity run independent reads
  with `tokio::try_join!`.
- `crates/core/src/items.rs`: `get_item` fetches the row and its audio together;
  `render_items` takes the audio rows instead of loading them.

Concurrency note: summary now holds up to 5 pool connections for a few milliseconds
(pool size is 20 in `main.rs`). If the pool ever becomes the bottleneck, the first
thing to revisit is this fan-out.

## Indexes

None added. Every WHERE and ORDER BY on these paths is already covered:
`items.content_id` (unique) and `items_kind_level_idx`, `item_audio` (item_id unique
with accent, voice), `sessions` primary key and `sessions_one_active_practice`,
`attempts_user_scored_idx` and `attempts_user_created_idx`, `mastery_states` and
`mastery_daily` primary keys, `skill_evidence_user_skill_idx`,
`weekly_reports` primary key and `weekly_reports_user_week_idx`.
A migration with nothing in it would only add risk, so there is no new migration.
Possible later work, not on a first-call path: `sessions (user_id, ended_at)` for the
weekly report job, and `count(*)` over all of a learner's attempts in
`week_numbers` grows with history (it reads an index, but could be bounded).

## Caching

Nothing added. The item bank is already cached in `Core::item_bank` with a TTL, and
plans are static in memory. Item rows and reference-audio URLs are not cached: the
URLs are presigned per request and expire.

## Guard tests

`crates/api-gateway/tests/ux5_query_budget.rs` counts sqlx statements through a
`tracing` layer on the `sqlx::query` target. For each endpoint it measures a small
data set, grows it (items, skills, days, attempts, reports) and asserts the statement
count is identical, plus a ceiling. Plans must run 0 statements. The auth lookup in
front of each request is constant and cancels out.

The p95 under 150 ms target needs the Phase 3 load test run against a staging build;
that was not run here.
