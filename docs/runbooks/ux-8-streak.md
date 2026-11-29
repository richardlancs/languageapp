# P5-UX-8 Habit and streak system

Decision D-UX-4 (`docs/04-ui-ux-overhaul.md`): one sentence counts as a day; a missed day
is repaired by practicing twice the next day; one automatic freeze a week. This page holds
the three-question check, the exact rules the server runs, and how to read day-7
retention from the beta.

## Three-question check

| Question | Answer |
| --- | --- |
| Does it reward the real behavior (speaking a little every day)? | Yes. The only thing that counts is a scored take, which means the learner spoke a sentence and it was scored. Opening the app, browsing lessons or listening does not count. One take is enough, so the daily bar is small. |
| Is the reward tied to real progress, not vanity points? | Yes. The streak is a count of days with real speaking practice, shown next to the mastery bars that measure progress. No points, badges or leaderboards are built. The repair asks for two different items, not the same take twice, so it adds real practice. |
| Could it shame or pressure someone anxious about their accent? | We kept that risk low. A missed day is covered automatically once a week, with no action and no warning. A second missed day can still be repaired the next day. The copy is calm ("One sentence is enough for today.", "A freeze covered yesterday."), and there is no copy about losing or breaking a streak. Reminders go out only when the streak is alive and the day is not done, at most once a day, at the time the learner picked. The streak is private and never compared with other learners. |

Result: passed. Revisit if beta feedback says the reminder or the "at risk" line feels like pressure.

## Rules (computed on the server)

Code: `streak()` in `crates/core/src/progress.rs`. Input: every local day (learner's time
zone) with at least one scored attempt, and how many distinct items got a scored take
that day (`repo::activity::streak_inputs`). Nothing new is stored. Freezes are worked out
from the calendar each time.

1. **A day counts** when it has at least one scored take (`attempts.status = 'scored'`,
   day cut from `scored_at` in the learner's zone).
2. **Freeze.** Each ISO week (Monday to Sunday) has one automatic freeze. It covers the
   first missed day of that week inside a streak. Freezes are used before repairs.
3. **Repair.** A missed day with no freeze left is repaired when the next day has scored
   takes on at least 2 different items (`REPAIR_ITEMS`). Only the missed day right before
   a practice day can be repaired.
4. **Reset.** Any other missed day ends the streak. In practice: two missed days in the
   same week (freeze, then repair) are the most a streak survives. A third missed day,
   or a second one that is not repaired, resets it. Missed days across a week boundary
   (Sunday and Monday) can both be frozen.
5. **Today is open.** Today is never a missed day. If yesterday needs a repair, the
   streak stays alive until today ends.
6. `current_days` counts practice days only. Covered days keep the streak alive but do
   not add to it. `best_days` is the longest streak counted the same way.

API (`Streak` in `openapi/openapi.yaml`): the existing fields are unchanged. Added fields,
all optional in the schema so older clients and servers still work:

- `freeze_used_this_week`: this ISO week's freeze has been used.
- `freeze_covered_yesterday`: yesterday was missed and the freeze covered it. The web app
  shows "A freeze covered yesterday."
- `repair_needed_today`: yesterday was missed with no freeze left. Takes on 2 different
  items today repair it.
- `at_risk`: the streak is alive and today is not done yet (no take today, or a repair
  still needs a second item). The web app shows "One sentence is enough for today."

## Reminders

Code: `Core::run_reminders` in `crates/core/src/reminders.rs`, called every minute by the
gateway (`crates/api-gateway/src/main.rs`). A push reminder goes out only when all of
these are true:

- the learner opted in (`/v1/me/reminders`) and has a device;
- their local time is at or after their chosen time and within `reminder_window`
  (default 3 h). There are no separate quiet hours: nothing goes out outside this window;
- the streak is alive (`current_days > 0`) and there is no scored take yet on that local
  date (`streak_at_risk`);
- no reminder has gone out for that local date (`reminder_log`, claimed before sending).

Due reviews no longer gate the reminder; the due count is still sent as `due_count`. The
reminder opens `/today`. Tests with a fake clock:
`reminders_only_go_out_when_the_streak_is_at_risk` and the other reminder tests in
`crates/api-gateway/tests/phase4_mobile.rs`.

## Reading day-7 retention from the beta (P5-QA-2)

No dashboard is built. Definition: of the learners who signed up on day 0, the share
with at least one scored take on day 7 (local day 7 after signup, UTC is fine for a
first read). Vision target: 35%.

Sources:

- `users.created_at` (signup) and `attempts` (`status = 'scored'`, `scored_at`) in
  Postgres. These cover every learner.
- `analytics_events` (local stand-in for ClickHouse) holds `attempt.scored` and
  `session.completed` events, but only for learners with an active `analytics` consent.
  Use it when the beta numbers must come from the consented analytics store only.

Query on the primary database (read replica if there is one), per signup cohort:

```sql
SELECT date_trunc('day', u.created_at)::date AS cohort,
       count(*) AS signed_up,
       count(*) FILTER (WHERE EXISTS (
           SELECT 1 FROM attempts a
            WHERE a.user_id = u.id AND a.status = 'scored'
              AND a.scored_at >= date_trunc('day', u.created_at) + interval '7 days'
              AND a.scored_at <  date_trunc('day', u.created_at) + interval '8 days'
       )) AS active_day_7,
       round(100.0 * count(*) FILTER (WHERE EXISTS (
           SELECT 1 FROM attempts a
            WHERE a.user_id = u.id AND a.status = 'scored'
              AND a.scored_at >= date_trunc('day', u.created_at) + interval '7 days'
              AND a.scored_at <  date_trunc('day', u.created_at) + interval '8 days'
       )) / count(*), 1) AS day_7_retention_pct
  FROM users u
 WHERE u.deleted_at IS NULL
   AND u.created_at < now() - interval '8 days'
 GROUP BY 1 ORDER BY 1;
```

For the consented-only view, replace `attempts` with
`analytics_events e WHERE e.subject = 'attempt.scored' AND e.ts ...`. Report the number with
the streak on, next to the cohort sizes. Cohorts under about 30 learners are too small to
decide on.
