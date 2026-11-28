# Phone-sized acoustic model: what it needs (Phase 4)

**Status (measured 2026-11-28 on an Apple M5 Max, CPU only):** the on-device core (`crates/mobile-core`) runs model A INT8 through its `LocalModel` seam on the host and matches the server scorer exactly: 0 differences over 761 phones on 40 speechocean762 test clips. A INT8 is too big for a phone. It is 358 MB on disk and needs about 1 GB peak RSS. No phone-sized model exists yet. This report sets the targets for one and the gates it must pass. Training or adopting that model is a person's decision (`docs/phase4-plan.md`). This phase downloaded no models and used no paid services.

## 1. What runs today (host, measured)

Model A is `facebook/wav2vec2-lv-60-espeak-cv-ft`: wav2vec2-large, 24 layers, 1024 dimensions, about 315 M parameters, CTC over 392 eSpeak IPA tokens at 20 ms frames (`ml/reports/p0-bakeoff.md`). `A.int8.onnx` is the dynamic MatMul-only INT8 export (`ml/export/export_onnx.py --int8`). The conv feature encoder and the weight-normalised positional conv stay fp32.

Each measurement is end-to-end `MobileCore::score_offline`: PCM16 to WAV, `clearspeak_audio::normalise`, ONNX inference, CTC alignment and GOP, `mdd-gbdt-v2` with L1 `zh`, and result assembly. The run uses 80 speechocean762 test clips (285.6 s of raw audio, 3.6 s mean) in a release build with a warm file cache. Peak RSS comes from `/usr/bin/time -l`, in a process that holds only the device core.

| Model file | On disk | Threads | Load | score p50 / p90 / max | ms per audio second, p50 / max | Peak RSS |
|---|---|---|---|---|---|---|
| `A.int8.onnx` | 357.8 MB | 1 | 331 ms | 278 / 457 / 716 ms | 85.2 / 110.5 | 1.04 GB |
| `A.int8.onnx` | 357.8 MB | 2 | 317 ms | 188 / 308 / 537 ms | 56.2 / 82.6 | 1.05 GB |
| `A.int8.onnx` | 357.8 MB | 4 | 332 ms | 125 / 200 / 314 ms | 37.5 / 47.5 | 1.04 GB |
| `A.onnx` (fp32, for scale) | 1.26 GB | 4 | 409 ms | 149 / 219 / 354 ms | 42.3 / 62.7 | 1.58 GB |

Parity (`tests/real_model.rs`, 20 and 40 clips, 1, 2 and 4 threads): spans, GOP, phone and word scores, verdicts, recognised phones, confidence and overall score are identical to `clearspeak_scoring::Scorer` with prosody off. The largest GOP difference and the largest confidence difference were both 0.0. Device and server paths take the same time (4 threads: 104 ms p50 each), so the port adds no overhead.

The core without a model is a 3.2 MB stripped arm64 macOS dylib (release, no `onnx` feature), and an 11.6 MB unlinked `aarch64-apple-ios` static library before dead-stripping. The bundled content (`skills.yaml`, `phonemes.json`, `l1_profiles/`, `feedback/`, `priors/`) is about 190 KB. The classifier adds 0.8 MB. The optional `lexicon_subset.json` adds 0.2 MB.

### On a phone (estimate, not measured)

No phone or simulator was available. Assume phone cores are 1.5 to 2 times slower than an M5 Max core on a recent flagship and 3 to 5 times slower on a mid-range Android phone. On those assumptions, A INT8 on one or two big cores takes about 0.5 to 0.7 s for a 4 s clip on a flagship and 1 to 1.7 s on a mid-range phone. Speed alone is borderline, but size and memory rule A out:

* At 358 MB, it would have to be an on-demand download.
* A peak RSS of about 1 GB risks the OS killing the app in the foreground on 3 to 4 GB phones.
* Full multi-core load costs battery and causes thermal throttling over a session.

## 2. Targets for the phone model

| | Target | Why |
|---|---|---|
| First-pass latency | at most 300 ms p95 for a 4 s clip, end of recording to `LocalResult`, on a 2021-class mid-range phone (2 cores or an NPU) | Feels instant. The server re-score follows. |
| Host proxy | at most 20 ms per audio second at p50, 1 thread, M5 Max (A INT8: 85) | Checkable here with `examples/host_latency.rs`. About 4 to 5 times less compute than A. |
| Size | at most 40 MB quantised; at most 25 M parameters | Fits in the bundle or a small asset pack. |
| Peak memory | at most 150 MB RSS while scoring | Safe on 3 GB phones. |
| Frame rate | 20 ms (320-sample hop) at 16 kHz | `clearspeak_speech::FRAME_MS = 20`. |
| Vocabulary | blank plus every token in `clearspeak_speech::tokens::posterior_tokens` | `PhoneVocab::new` requires them. 42 labels are enough (as in `FakeModel`), down from A's 392. |
| Interface | `LocalModel::log_posteriors` returning `[frames x vocab]` log_softmax | Core ML on iOS, and NNAPI, LiteRT or ORT Mobile on Android, in Swift or Kotlin. The rest stays in shared Rust. |

## 3. Distillation target

* **Teacher:** A. Use FT plus its GBDT instead if it is adopted (`ml/reports/p2-finetune.md`).
* **Student:** a small CTC encoder at 20 ms frames. Two candidates:
  * DistilHuBERT-style, 4 to 6 transformer layers at 384 to 512 dimensions, about 15 to 25 M parameters;
  * Conformer-S, about 10 M parameters.

  Candidate D (wav2vec2-base, about 95 MB INT8) is too large as the final model. It could serve as an intermediate teacher.
* **Loss:**
  * KL to the teacher's frame posteriors over blank plus the 41 posterior tokens, renormalised (what GOP and the classifier read);
  * plus CTC on the canonical phones, to keep alignment and spans sharp;
  * optionally, L2 on the teacher's per-phone GOP.
* **Data:**
  * speechocean762 train (CC BY 4.0);
  * LibriSpeech (CC BY 4.0) for native speech;
  * teacher pseudo-labels on both.

  L2-ARCTIC stays evaluation-only (CC BY-NC). No user audio is used until consent exists.
* **Classifier:** retrain the GBDT on the student's features (`ml/mdd/`: `features.py extract|segment`, `gbdt.sh`). Ship the student and its GBDT as a pair. Until then, the device can use `Classifier::threshold_baseline()` (`mdd_model_path: None`).
* **Quantisation:** full INT8 including the conv front end. A student without weight norm makes this possible, unlike A. On iOS, use Core ML with float16 for the Neural Engine.

## 4. Gates for adoption

Measure all gates through this crate's pipeline on the speechocean762 test split: `tests/real_model.rs` and `examples/host_latency.rs` with `MODEL_PATH` set to the student, plus `clearspeak-scoring mdd-eval`.

1. MDD F1 within 0.03 of the Phase 1 pipeline (A + `mdd-gbdt-v2`: 0.562).
2. Precision at or above A's at the UI confidence threshold of 0.5. False alarms are worse than misses for a first pass.
3. Native PER (LibriSpeech test-clean) at most 2 points above A's 8.6%.
4. At least 90% of phones get the same verdict as the server re-score. `apply_server_result` already reports `changed_verdicts`, so the apps can report this in the field later, with consent.
5. Latency, size and memory as in section 2: host proxy first, then real phones (needs Xcode, Android Studio and devices; a person's job).

## 5. Reproduce

    set -a; . ./.env; set +a          # MODEL_PATH, LEXICON_PATH, CLEARSPEAK_ML_DIR (gitignored)
    cargo test -p clearspeak-mobile-core --release --test real_model -- --nocapture
    cargo build -p clearspeak-mobile-core --release --example host_latency
    for t in 1 2 4; do /usr/bin/time -l target/release/examples/host_latency 80 $t; done
    MODEL_PATH=$CLEARSPEAK_ML_DIR/models/A.onnx target/release/examples/host_latency 80 4

`MOBILE_PARITY_N` (default 20) and `MOBILE_THREADS` (default 4) tune the parity test. Run-to-run noise is about 10% at p50 and up to 2 times at the tail.
