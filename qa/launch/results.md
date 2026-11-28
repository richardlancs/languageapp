# Suite results on `phase3/qa` (= `phase3/integration` at a2a9d8a), 2026-11-28

| Suite | Command | Result |
|---|---|---|
| Rust workspace | `DATABASE_URL=postgres://richardlan@localhost/cs3_qa cargo test --workspace` | 86 test binaries, 409 passed, 0 failed, 1 ignored (`live_ollama_twenty_turns_stay_on_scenario`, needs Ollama) |
| Contract | `BIN_DIR=target/debug qa/contract/run.sh` (db cs3_qa_contract) | exit 0; 45/50 operations tested; "3720 generated, 3720 passed"; known failures 0; 3 warnings (see test plan gaps) |
| Core loop e2e, fake | `BIN_DIR=target/debug qa/e2e/run.sh --fake` (db cs3_qa_e2e) | `== PASS` |
| Web unit | `pnpm test` | 17 files, 121 tests passed |
| Web typecheck / lint | `pnpm typecheck`, `pnpm lint` | clean (no output after the tsc/eslint banners) |
| Site | `npm test` in web/site | 9 pass, 0 fail |
| Web e2e (mock) | `pnpm e2e` | 20 passed (1.8m), chrome + chrome-mobile |
| axe + keyboard | `qa/a11y` | 55 page-states per viewport; critical 0, serious 3 states (2 sources), see `qa/a11y/report.md` |
| Real-stack e2e | not run | needs scoring, S3, model |
