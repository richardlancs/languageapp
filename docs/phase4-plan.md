# Phase 4 build plan: mobile

Goal (`docs/01-roadmap-and-phases.md`, `sections/mobile-future.md`): bring the same engine to phones, with offline drills, review reminders and on-device first-pass scoring that the server re-scores when online.

## What this Mac can and cannot build

- No Xcode and no Android SDK are installed, so native iOS/Android apps cannot be compiled, signed or run here. Installing them (Xcode from the App Store with an Apple ID; Android Studio) and the Apple/Google developer accounts are a person's job.
- So Phase 4 ships the parts that work and can be tested now: an installable **PWA** with offline drills and reminders (works on Android Chrome and iOS Safari 16.4+ home-screen apps), **Capacitor** shells for iOS and Android generated over the same web app (ready to open in Xcode/Android Studio), the **Rust mobile core** with UniFFI bindings (built and tested on the host, Swift/Kotlin sources generated), and the **backend** for sync, push and Apple sign-in.

Constraints: local only, no paid services, no new model downloads, at most 3-4 agents, Opus only for the mobile core.

## Branches and ownership

| Branch | Owns | Model |
|---|---|---|
| `phase4/backend` | `crates/api-gateway`, `crates/core`, `crates/store` (migration `..14_phase4_mobile.sql`), `crates/events`, `openapi/` | Sonnet |
| `phase4/app` | `web/app/` (PWA, offline, reminders, Capacitor config), `mobile/` (generated Capacitor `ios/` and `android/` projects, native-shell docs) | Sonnet |
| `phase4/core` | new `crates/mobile-core` (UniFFI), `ml/mobile/` (model size/latency study), `docs/mobile-core.md` | Opus |

Root `Cargo.toml` (adding `crates/mobile-core`), `.env.example` and CI are edited by the lead at integration; agents list what they need.

## Interfaces (frozen for Phase 4)

1. **Drill pack.** `GET /v1/drill-packs?l1=&accent=&size=` returns a manifest `{ pack_id, version, created_at, items: [Item], audio: [{ item_id, accent, url, sha256, bytes }], expires_at }`, built from the learner's due and focus skills plus a fixed fallback set. Packs are immutable per `(pack_id, version)`; clients cache items and reference audio and refresh when `version` changes.
2. **Offline attempts.** Each offline attempt gets a client UUID (`client_attempt_id`) and keeps its audio locally. `POST /v1/attempts/batch` uploads up to 20 at once (multipart: one JSON part `attempts: [{ client_attempt_id, item_id, recorded_at, local_result? }]` plus `audio_<client_attempt_id>` parts). It is idempotent on `client_attempt_id`, re-scores each attempt on the server, and returns `[{ client_attempt_id, attempt_id, status }]`; results arrive over the WS and `GET /v1/attempts/{id}` as today. `local_result` (the on-device verdicts) is stored only for comparison and never shown as the final result once the server has scored.
3. **Reminders and push.** `POST /v1/devices` registers `{ platform: web|ios|android, token|web_push_subscription, locale, time_zone }`; `DELETE /v1/devices/{id}`. The server sends a review reminder at most once a day when due reviews exist, at the learner's chosen local time, only with the `reminders` opt-in. Web Push uses VAPID (`WEB_PUSH_VAPID_PUBLIC_KEY`, `WEB_PUSH_VAPID_PRIVATE_KEY`, generated locally) and is testable in Chrome; APNs and FCM senders are ports with fakes, since they need Apple/Google accounts.
4. **Apple sign-in.** `apple` joins `google` in `/v1/auth/oauth/{provider}/start|callback` (OIDC with the ES256 client-secret JWT from `OAUTH_APPLE_TEAM_ID`, `OAUTH_APPLE_KEY_ID`, `OAUTH_APPLE_PRIVATE_KEY`, `OAUTH_APPLE_CLIENT_ID`), plus `POST /v1/auth/apple/native` that accepts an identity token from the native Sign in with Apple sheet. Disabled (404) when unset; `/v1/config` reports it.
5. **Mobile core (`clearspeak-mobile-core`).** UniFFI API: `MobileCore::new(config)`, `load_pack(manifest_json, dir)`, `score_offline(item_id, pcm16_16k) -> LocalResult` (phones with verdicts and confidence, `model_version`, `first_pass: true`), `feedback(local_result, l1, ui_lang) -> [FeedbackTip]`, `next_offline_item(state) -> ItemChoice`, `apply_server_result(attempt_json)` to replace local verdicts. It reuses `clearspeak-speech`, `clearspeak-mdd`, `clearspeak-engine` and `clearspeak-audio` without server-only dependencies. Inference goes through a `LocalModel` trait: the ONNX path (model A INT8, 358 MB) runs on the host for tests; the report in `ml/mobile/` states what a phone-sized model needs (distillation target, size, latency) because no small model exists yet.
6. **Web/PWA client.** Service worker caches the app shell and the current drill pack; IndexedDB stores pack items, reference audio and queued offline attempts; the queue flushes through interface 2 on reconnect; reminders use interface 3. The Capacitor shells load the same build and use native mic permission prompts and local notifications.

## Only a person can do

- Install Xcode and Android Studio; enrol in the Apple Developer Program and Google Play Console.
- Create the Apple Services ID, key and team settings for Sign in with Apple; APNs key; FCM project.
- Build, sign and test the native shells on real phones; store listings and privacy labels.
- Train or approve a phone-sized acoustic model.
