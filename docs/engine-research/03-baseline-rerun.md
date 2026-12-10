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

### Resolution of the 2 parity failures
Not an engine bug and not Python package drift. The test read the service variable `MODEL_PATH`,
which `.env` points at `A.int8.onnx`, while both Python references run fp32. With fp32 on both sides
all 3 real-model tests pass (mean |dGOP| 0.0000, 0 flags differ). Per-frame log-posteriors on 3 so762
clips: Rust fp32 vs Python ORT fp32 max 2.1e-4; Rust int8 vs fp32 mean 0.33-0.44 nats, enough to move
CTC boundaries. Fix: the parity tests read `PARITY_MODEL_PATH` instead (committed).

Side findings for the tournament:
- INT8 output depends on the ONNX Runtime build (Rust ort-sys 2.0.0-rc.13 vs Python onnxruntime
  1.32.0 differ by 0.07-0.17 nats on the same INT8 file; fp32 agrees to 1e-4). Any training features
  must come from the Rust INT8 path the product ships, or the classifier sees a different input.
- No test guards production INT8 against fp32. A tolerance-based INT8-vs-fp32 check (GOP and flags)
  is added to the work list. Whether INT8 costs accuracy is measured in the tournament (fp32 vs INT8
  as separate entrants).

### INT8 vs fp32 (measured 2026-12-10, Rust, v3 classifier, strictness clear)

| so762 test clips | Phones | Mean / max abs dGOP | Phone level changed | Utterance check or phone set changed |
|---|---|---|---|---|
| 50 | 899 | 0.098 / 3.67 | 1.56% | 0 |
| 200 | 2,942 | 0.138 / 7.45 | 2.41% | 3 |
| 500 | 8,596 | 0.139 / 7.45 | 2.58% | 4 |

Changes go both ways (at N=500: accented->native 48, native->accented 51, wrong->native 28,
native->wrong 18). About 2.5% of single-phone verdicts depend on quantization; the production
scorecard already includes this, since it was measured on INT8. A full fp32 scorecard needs a
classifier trained on fp32 features (the source check correctly refuses fp32 with the v3 classifier).
Guard test `int8_vs_fp32_tolerance` added (limits about 1.5x the N=200 values). The source check now
reads the v3 `model` key, treats a declared sha256 as authoritative, and names the training file.
Verified on the Mac: self_test 7/7, real_model 4/4, clippy and fmt clean.
