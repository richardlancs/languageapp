# Serving the B + ZIPA-small fusion in Rust

Behind `SCORING_ACOUSTIC=fusion-b-zipa` (default `single`, so production behaviour is unchanged until
the flag is set). Built on Richard's Mac; code lands on this branch from the Mac's `engine/local`.

## Steps and parity evidence

| step | what | evidence |
|---|---|---|
| 1 | Export B (fp32 + INT8 + vocab) and serve ZIPA-small (`zipa-small-crctc-500k.onnx` + tokens) | hashes in `~/clearspeak-models/candidates/B-onnx/SERVING_MANIFEST.json`; B loads through `crates/inference` unchanged |
| 2 | `crates/inference`: `fbank.rs` (lhotse-compatible 80-bin Kaldi fbank, own 512-point FFT, no new dependencies) and `zipa.rs` (`ZipaModel`) | 100 so762 clips: fbank vs lhotse max 5.6e-3, only in near-silent floor bins (99th percentile ≤ 2.3e-4; lhotse's own f32-vs-f64 gap is 3.4e-4). ZIPA log-probs vs Python max 1.8e-4; argmax identical on 15,301 / 15,301 frames |
| 3 | `crates/speech/src/units.rs`: ZIPA unit inventory, phone→unit table, f64 aligner with `ctc_align.py` tie rules, GOP / segment features for multi-unit phones (A/B espeak path untouched) | 300 so762 train clips, 4,477 phones: identical alignments (frames, start, duration), 0 categorical mismatches, continuous features ≤ 1.2e-4 (p99 ≤ 3e-5) |
| 4 | `crates/mdd` fused v3 format (152 columns = v2 + ZIPA z-features, required `feature_source_secondary`), `strict::levels_v3_with`, scorer runs B and ZIPA on parallel threads, config check `check_classifier_secondary` (refuses fused-without-flag, flag-without-fused, hash mismatch) | new tests: mdd `fused.rs` 3, self_test 2; end-to-end smoke on 33 test clips, 0 errors |
| 5 | Rust-vs-Python scores, full scorecard, paired comparison, recording conditions, latency and memory | **pending on the Mac** |
| 6 | Golden self-test entry, fmt, clippy `-D warnings`, workspace tests | **pending on the Mac** |

## Rollback
Unset `SCORING_ACOUSTIC` (or set `single`). The single-model path, its classifier file and its
self-test entry are unchanged, and the config refuses a fused classifier without the flag, so a
half-configured deployment fails at start-up instead of scoring with the wrong features.

## Adoption rule
The flag stays off by default until step 5 shows the Rust fusion reproduces the stage 2 Python gains
on the frozen test half (see `09-tournament-stage2.md`) and passes every scorecard gate in
`00-plan.md`, including p95 latency ≤ 600 ms.
