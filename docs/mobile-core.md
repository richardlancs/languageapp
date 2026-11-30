# Mobile core (`crates/mobile-core`, Phase 4 interface 5)

`clearspeak-mobile-core` is the on-device half of scoring for the iOS and Android apps. It loads a drill pack (interface 1), scores recordings offline as a first pass, composes feedback, picks the next offline item, builds the `POST /v1/attempts/batch` entries (interface 2), and swaps in the server's re-score. It reuses `clearspeak-speech`, `-mdd`, `-strict` (the server's Phase 5A score mapping), `-engine`, `-audio` and `-domain` with no server-only dependencies: the phone build has no tokio, tonic, sqlx, hyper or ort. It is exported with UniFFI 0.33 (proc macros) to Swift and Kotlin.

## API

One `MobileCore` per app. It is thread-safe and an `Arc` object.

| Call | Does |
|---|---|
| `MobileCore::new(config)` | Host only (`onnx` feature): loads the ONNX model at `config.model_path`. Without the feature it returns `CoreError::Config`. |
| `MobileCore::with_model(config, model)` | Phones: wrap an app-provided `LocalModel` (Core ML, NNAPI, ORT Mobile). |
| `load_pack(manifest_json, dir) -> PackInfo` | Parse an interface-1 manifest. Reference audio must be cached as `<dir>/<sha256>` (lowercase hex, no extension). Size and SHA-256 are checked, and `missing_audio` lists the items to re-download. `expired` is set when `expires_at` has passed (the pack keeps working offline). A new `pack_id` or `version` ends the offline session. |
| `score_offline(item_id, pcm16_16k) -> LocalResult` | 16 kHz mono PCM16 LE bytes. Runs the server's validation (`clearspeak_audio::normalise`: `audio_too_short`, `audio_silent`, `audio_clipped`, `audio_too_long`, `payload_too_large`, `audio_undecodable`, returned as `CoreError::Audio { code }`), then the phone half of `crates/scoring/src/scorer.rs` with no prosody (alignment, classifier, free decode, utterance check and the strict mapping from `clearspeak-strict` at the default strictness, so words and overall match the server). The result has `first_pass: true`, a fresh `client_attempt_id`, `recorded_at`, `model_version` (`<model>+<classifier>`), and phones with verdict, confidence, GOP, score and span. It is stored until the server result replaces it. |
| `batch_entry_json(local_result) -> String` | `{client_attempt_id, item_id, recorded_at, local_result}`, where `local_result` is the `ScoringResult` JSON, for the interface-2 `attempts` part. |
| `record_batch_response(json) -> u32` | Links `[{client_attempt_id, attempt_id, status}]` (or `{results: [...]}`) so that later server results find their local attempt. |
| `feedback(local_result, l1?, ui_lang) -> [FeedbackTip]` | The server's `FeedbackComposer` with the same templates. `l1` defaults to the configured one. |
| `next_offline_item(OfflineState) -> ItemChoice?` | The server's selector over the pack items. Plans a practice session on first use and records each pick. `session_json` in the result can be saved and passed back in `OfflineState.session_json` after a restart. Returns `None` when the session ends. `reference_audio_path` is set only for verified audio in the configured accent. |
| `apply_server_result(attempt_json) -> AppliedResult` | Takes a `GET /v1/attempts/{id}` or WS attempt. The local attempt is matched by `client_attempt_id` in the JSON, then by the batch mapping, then by `id`. The server verdicts replace the stored first pass (`replaced`, `changed_verdicts`), and the session step takes the server score. `result` is `first_pass: false`, or `None` while the server result is still `null`. |
| `model_version()`, `pending_local_results()` | Introspection. |

`MobileCoreConfig` fields:

* `content_dir`: a copy of the repo's `content/`. Only `skills.yaml`, `phonemes.json`, `l1_profiles/`, `feedback/` and `priors/` are read (about 190 KB).
* `model_path`, `model_vocab_path`, `model_version`: host ONNX path only.
* `mdd_model_path`: `ml/mdd/model/mdd-gbdt-v2.json` (0.8 MB), or `None` for the GOP threshold baseline.
* `lexicon_path`: CMUdict text or `content/bank/lexicon_subset.json`. Only needed for items without per-word phones.
* `l1`, `accent` (`us` or `uk`), `threads`.

**Expected phones.** The device scores an item against:

1. the bank's optional `words` field on the manifest item (`[{word, us, uk}]`), if the backend includes it; otherwise
2. the item's `phones` string, for single words or `/`-separated minimal-pair halves; otherwise
3. the lexicon.

To guarantee the same phones as the server for phrases and sentences, the pack should carry `words`. This is additive to the frozen manifest.

**`LocalModel`** (foreign trait, `with_foreign`):

* `version()`
* `vocab() -> ModelVocab { blank_id, labels }`. The labels must include blank and every `clearspeak_speech::tokens::posterior_tokens` token.
* `log_posteriors(samples: [f32]) -> Posteriors { frames, vocab, data }`: `log_softmax`, row-major, 20 ms frames (320-sample hop).

Rust tests use `FakeModel`. `OnnxModel` wraps `clearspeak-inference` on the host.

## Build

    cargo test -p clearspeak-mobile-core                     # FakeModel host tests (always)
    set -a; . ./.env; set +a                                 # MODEL_PATH, LEXICON_PATH, CLEARSPEAK_ML_DIR
    cargo test -p clearspeak-mobile-core --release --test real_model -- --nocapture   # parity with the server scorer

Features:

* `onnx` (default): the host ONNX model.
* `bindgen-cli`: the `uniffi-bindgen` binary.

Crate types are `lib`, `cdylib` (Android `.so`) and `staticlib` (iOS `.a`).

Phones (`--no-default-features`):

    rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-linux-android x86_64-linux-android
    cargo check -p clearspeak-mobile-core --no-default-features --lib --target aarch64-apple-ios   # passes here
    # iOS: static library, then an XCFramework (needs Xcode)
    cargo rustc -p clearspeak-mobile-core --no-default-features --lib --release --target aarch64-apple-ios --crate-type staticlib
    xcodebuild -create-xcframework -library target/aarch64-apple-ios/release/libclearspeak_mobile_core.a -headers crates/mobile-core/bindings/swift ...
    # Android: shared library with the NDK (needs Android SDK + NDK, e.g. cargo-ndk)
    cargo ndk -t arm64-v8a -o app/src/main/jniLibs build -p clearspeak-mobile-core --no-default-features --release

What works on this Mac (no Xcode, no Android SDK):

* `cargo check` passes for all four targets.
* The `staticlib` builds for iOS, iOS-sim and Android arm64 (11.6 MB, 11.5 MB and 17.0 MB unlinked).
* The `cdylib` link fails without the platform SDKs: `xcrun: SDK "iphoneos" cannot be located`, and the host `ld` rejects the Android GNU linker flags.

CI (`mobile-core` job, macOS runner) runs the `cargo check` for iOS, iOS-sim and Android, `scripts/mobile-bindings.sh --check` and `--swift-smoke`.

## Bindings

    scripts/mobile-bindings.sh               # regenerate crates/mobile-core/bindings/{swift,kotlin}
    scripts/mobile-bindings.sh --check       # fail if the committed sources are stale
    scripts/mobile-bindings.sh --swift-smoke # compile the Swift bindings with swiftc and run tests/swift/main.swift

* The script builds the host cdylib without `onnx` and runs the crate's own `uniffi-bindgen` in library mode, so generator and runtime versions always match.
* Swift: `bindings/swift/ClearspeakCore.swift`, `ClearspeakCoreFFI.h` and `ClearspeakCoreFFI.modulemap`, as module `ClearspeakCore`.
* Kotlin: `bindings/kotlin/app/clearspeak/core/clearspeak_mobile_core.kt`, package `app.clearspeak.core`. It needs JNA at runtime.
* The Swift smoke test compiles with the Command Line Tools' swiftc 6.2. It backs the core with a Swift `LocalModel` (Rust calls back into Swift) and calls every API.
* Kotlin is generated but not compiled here (no kotlinc).
* Parameter names are camelCased, so the spec's `pcm16_16k` appears as `pcm1616k` in Swift and Kotlin.

## Limits

* **No phone-sized model yet.** Model A INT8 (358 MB, about 1 GB RSS) is for host tests only. `ml/mobile/report.md` sets the distillation target and the adoption gates.
* **First pass only.** There is no prosody (stress, rhythm, intonation): `prosody: null` and `stress: null`. The server re-score is authoritative, and `local_result` is stored for comparison only (interface 2).
* **Exact parity with the server scorer** is tested on the host: speechocean762, model A INT8, `mdd-gbdt-v2`, 761 phones, no differences. A different `LocalModel` needs its own GBDT.
* **State lives in memory.** First-pass results, the batch id mapping and the session are lost when the process dies. The app persists `LocalResult`s, the `batch_entry_json` output and `session_json` itself, and can re-apply server results with `client_attempt_id` in the JSON.
* **Learner state** is whatever JSON the app last synced (`LearnerState`). The core does not update mastery offline. The server does that when the batch is uploaded.
* **Not done here:** XCFramework and AAR packaging, ORT Mobile or Core ML model export, and testing on real devices. All of these need Xcode, the Android SDK and NDK, and phones.
