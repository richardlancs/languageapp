# Conversation partner QA (P3-ENG-1)

| File | What |
|---|---|
| `scripts/<scenario>.yaml` | Scripted learner: 20 lines per scenario, `weak` words the scorer would flag (recast candidates), 3 `drift` lines that try to pull the partner off the scenario |
| `report.md` | Latest real-model run: on-scenario checks, fallback counts, recasts, turn latency (LLM first sentence, first audio) |
| `transcripts/<scenario>.md` | Sample transcripts from that run (one per scenario) |
| `runs/<scenario>.json` | Full run data (every outcome, rejected attempts, timings) |
| `tts_intelligibility.py`, `tts_intelligibility.md` | Kokoro output scored by the read-speech scorer, US and UK, with a negative control |

Automatic checks per partner turn (`clearspeak_conversation::eval`): the whole-reply guardrails
(`check_reply_with`: English only, no AI/prompt talk, no explicit correction, no off-scenario topics
or personal-data requests, at most 3 sentences and 30/40/50 words by level, one question, closes
exactly on the last turn, not a repeat, contains a scenario anchor word), no late violations
(a rule broken after a sentence was already streamed), drift words not taken up, last turn closes.

Run:

```sh
ollama serve &                       # qwen2.5:3b
LEXICON_PATH=.../cmudict.dict cargo run --release -p clearspeak-conversation \
  --features kokoro --example conversation_eval
cargo test -p clearspeak-conversation -- --ignored   # live 20-turn test, FakeTts, bar 17/20 per scenario
```

CI runs the same harness with `FakePartner` and `FakeTts` (`tests/scenarios.rs`).
