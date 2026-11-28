# qa/security

- `check_dsar_coverage.py [migrations_dir ...]`: static check that every table with learner data in the given migration directories is covered by `clearspeak_dsar::EXPORT_TABLES` and `DELETE_ORDER` (or exempted/anonymised with a reason). Defaults to this checkout; pass sibling worktrees' `crates/store/migrations` to check unmerged branches. Exit 1 on a gap.
- The live-schema test is `crates/dsar/tests/live_schema.rs` (needs Postgres `cs3_security`; override with `DSAR_TEST_DATABASE_URL`).
- Findings and tool output: `docs/security/review-p3.md`. Pen-test scope: `docs/security/pentest-scope.md`.
