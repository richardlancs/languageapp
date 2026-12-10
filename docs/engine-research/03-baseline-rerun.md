# Baseline re-run (main at ae97896), 2026-12-10

Machine: Richard's Mac (Apple silicon, CPU, ONNX Runtime). Model `A.int8.onnx`, classifier
`mdd-gbdt-p5a-v3`. Accent ladder: 3,384 clips, 0 scorer errors. Command:
`SCORING_SELF_TEST=off qa/accuracy/run.sh qa/accuracy/rerun/ae97896-<strictness> --strictness <s>`.

**Reproducibility:** every metric in all three strictness scorecards matches the committed
`qa/accuracy/int/v3-graded-*.json` exactly; only latency and wall time differ.

## Strictness `clear` (all halves, after the UI confidence filter)

| Metric | Pooled | so762 (real L2) only |
|---|---|---|
| Non-native phones, recall / precision | 0.833 / 0.851 | **0.530 / 0.526** |
| Wrong phones, recall / precision | 0.918 / 0.843 | 0.677 / 0.428 |

- Native phones flagged wrong / accented: 0.5% / 0.2%.
- Off-target caught: 98.3% (misses are all shuffled words, 87/96 caught).
- Median overall: native 98, mild 84, moderate 91.5, strong 45. 291 of 1,120 strong clips score
  above 70 (max 97): score-separation gate fails.
- Per-L1 recall gap 0.158 (fails; real speech vs synthetic, see 5A results).
- Guards: native below 80 0.9%, mild called wrong 0.4%, strong rejected 1.3% (all pass).
- Latency p50 120 ms, p95 259 ms. Wall time 471 s.
- Not measured by the harness yet: free speech, live-stack parity, L2-ARCTIC.

`intelligible` (p95 291 ms) and `near_native` (p95 258 ms) also match their committed files;
`near_native` still fails the native-below-80 guard (3.4%).

## Test suite (`cargo test --workspace --no-fail-fast`, 685 s)

497 passed, 110 failed, 3 ignored. 108 failures are database tests that could not reach a test
Postgres (environmental). **2 are real engine findings** in `crates/scoring/tests/real_model.rs`:

- `real_model_gop_parity_and_grpc`: mean |dGOP| Rust vs Python reference 0.088 (limit 0.05, max
  1.47) over 20 so762 clips.
- `real_model_mdd_feature_parity`: alignment frames differ; 5 flags differ (p_error diff 0.23). The
  Python classifier on Rust features matches to 3e-8, so the drift is upstream of the classifier
  (posteriors or alignment). Suspects: Python stack versions (torch 2.15, transformers 5.24) or the
  fp32-vs-int8 model. Unresolved; Rust/Python parity cannot be claimed until it is.

## Local inventory
Present: model A (fp32 + int8), Whisper large-v3-turbo, Kokoro, speechocean762, LibriSpeech
test-clean, CMUdict, accent-ladder audio (185 MB), Python 3.12 venv with torch, transformers, onnx,
onnxruntime, lightgbm. Absent: model B, ZIPA, POWSM, L2-ARCTIC, any newer ASR.
