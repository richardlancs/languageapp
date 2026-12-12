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
| 5 | Rust-vs-Python scores, full scorecard, paired comparison, recording conditions, latency and memory | fused verdicts identical on 8,528 / 8,528 phones (500 train clips, max probability gap 3e-8); flag off, A byte-identical on all 1,679 test clips. Results below |
| 6 | Golden self-test entry, fmt, clippy `-D warnings`, workspace tests | golden entry added; fmt and clippy clean; 528 tests pass; 108 database tests (api-gateway, dsar, store) not run because the test Postgres was down, untouched crates |

## Rust scorecard vs the retrained A control (`clear`; * = paired speaker bootstrap 95% CI excludes 0)

| metric | test half (1,679 clips) | dev half (1,705 clips) |
|---|---|---|
| pooled non-native recall | 0.815 → 0.853\* | +0.025\* |
| pooled wrong recall | 0.881 → 0.920\* | +0.013\* |
| so762 wrong recall | 0.689 → 0.791\* | +0.085\* |
| so762 non-native recall | n.s. | +0.091\* |
| so762 non-native precision | n.s. | +0.043\* |
| pooled precision | non-native 0.829 → 0.811, wrong 0.828 → 0.793 (n.s.) | n.s. |

5A gates: passes everything A passes except off-target catch, 0.955 vs A's 0.973 (that check uses the
primary model's free decode, now B). Score separation and the per-L1 gap fail for both, as before.

### Recording conditions (587 clips; wrong-call precision / recall)

| condition | A | fusion |
|---|---|---|
| SNR 5 dB | 0.177 / 0.539 | 0.347 / 0.675 |
| SNR 10 dB | 0.298 / 0.596 | 0.430 / 0.737 |
| phone 8 kHz | 0.434 / 0.661 | 0.445 / 0.766 |
| reverb RT60 0.5 s | 0.271 / 0.655 | 0.339 / 0.788 |
| opus 16 kbps | 0.422 / 0.713 | 0.445 / 0.792 |

Native false flags at SNR 5 (wrong / accented): 2.7% / 3.7% → 1.8% / 2.1%. With the quality gate on,
most flags at SNR 10 and 5 are withheld for both; the fusion's remaining flags are more precise
(0.69–0.74 vs 0.49–0.55) at about twice A's recall.

### Cost (Mac CPU, one clip at a time)
Latency p50 / p95 120 / 271 ms (A: 119 / 281), models in parallel with 4 threads each. Peak memory
1.37 GB (A: 1.08 GB). Model files 358 MB (B INT8) + 260 MB (ZIPA-small), never committed.

### Before turning the flag on
The off-target catch regression (−0.018) must be fixed or accepted: the simplest fix is to keep A's
free decode (or ZIPA's) for the utterance check only, at the cost of a third model load.

## Rollback
Unset `SCORING_ACOUSTIC` (or set `single`). The single-model path, its classifier file and its
self-test entry are unchanged, and the config refuses a fused classifier without the flag, so a
half-configured deployment fails at start-up instead of scoring with the wrong features.

## Adoption rule
The flag stays off by default until step 5 shows the Rust fusion reproduces the stage 2 Python gains
on the frozen test half (see `09-tournament-stage2.md`) and passes every scorecard gate in
`00-plan.md`, including p95 latency ≤ 600 ms.
