# Section brief: Mobile (Phases 4 to 6)

**Owner:** mobile lead / mobile agent
**Read first:** `docs/phase4-plan.md`, `docs/mobile-core.md`, `ml/mobile/report.md`, `mobile/README.md`

(The file keeps its old name so existing links work.)

## Mission

Put the same coach in the learner's pocket: drills on the commute with no signal, a reminder at the right time, and the same verdicts as the web. One web build runs as the PWA and inside the iOS and Android shells; the Rust mobile core gives the shells the same scorer, feedback and engine as the server.

## Where Phase 4 left it

Built and merged: PWA with offline queue and reminders, Capacitor shells (generated, never compiled), Rust mobile core with UniFFI (exact parity with the server scorer; Swift bindings compile; Kotlin not compiled), drill packs, offline batch attempts, devices, Web Push and Apple sign-in on the server.

Open: the shells cannot reach the API from their bundled origin; nothing has run on a real phone; push to APNs and FCM is faked; model A INT8 (358 MB, about 1 GB peak memory) is too big for a phone.

## Rules that still hold

- Everything goes through the versioned REST and WebSocket API. No logic only the web has.
- Token auth works without cookies for native clients; cookie auth stays for the web.
- The server's verdict is final. A local result is a first pass and is replaced by `apply_server_result`.
- Native code is a thin shell: mic, notifications, store billing, sign-in sheets, model runtime. Product logic lives in the web build or the Rust core.

---

## Phase 5

### P5-MOB-1 Server address for native shells
Decision D-5.1 (not yet approved; recommendation below). The web build reads its API base from build-time config (`VITE_API_URL` or equivalent) per environment, so a staging build talks to staging and a production build to production. No user-facing server field. Debug builds may expose a hidden override for local testing. The shells authenticate with bearer tokens from the existing token flow, not cookies. The API allows credentialed CORS only for `capacitor://localhost` and `https://localhost`, from an allowlist in config. WebSocket auth takes the token too.
**Done:** a bundled (not hosted-mode) iOS and Android build signs in, records, scores, gets results over the WebSocket and works offline against staging; the e2e suite covers token auth from a non-same-origin client.

### P5-MOB-2 iOS app
Open `mobile/ios` in Xcode, set team and bundle id, compile, run on a simulator and one real iPhone. Native mic permission prompt, local notifications, native Sign in with Apple sheet posting the identity token to `POST /v1/auth/apple/native`, APNs token registration through `POST /v1/devices`. Offline drills follow D-5.2: record, play reference audio, queue for server scoring, no on-device model. TestFlight internal build.
**Done:** core loop, offline drill and a reminder work on a real iPhone; build on TestFlight.
**Needs Richard:** Xcode installed; Apple Developer Program; bundle id, Services ID, Apple sign-in key, APNs key.

### P5-MOB-3 Android app
Same as P5-MOB-2 for `mobile/android`: compile the Kotlin bindings, run on an emulator and one real phone, FCM registration, Play internal testing track.
**Done:** same checks as P5-MOB-2 on a real Android phone; build on the internal track.
**Needs Richard:** Android Studio installed; Google Play Console; Firebase project.

### P5-MOB-4 Store billing
StoreKit 2 on iOS and Play Billing on Android for the Pro subscription (decision D-5.4). The server verifies each purchase (App Store Server API, Play Developer API), handles server notifications for renewal, cancel and refund, and maps them to the same `entitlements` as Stripe. One account, one entitlement, whichever store sold it.
**Done:** sandbox purchase, renewal, cancel and refund on both stores change entitlements correctly; a web subscriber signs into the app and has Pro.
**Needs Richard:** store products created; paid-app agreements, tax and banking in App Store Connect and Play Console.

---

## Phase 6

### P6-ML-3 Ship the student model on device
Owned with ML. Once P5-ML-3 passes its host gates, package the student and its classifier as an on-demand asset (iOS On-Demand Resources or a background download; Play Asset Delivery). Implement `LocalModel` with Core ML on iOS and LiteRT or ORT Mobile on Android. Measure gate 5 of `ml/mobile/report.md` on a 2021-class mid-range phone. With consent, report `changed_verdicts` from `apply_server_result` so we know the field agreement. A flag in `/v1/config` turns on-device scoring off remotely.
**Done:** gate 5 passes; field agreement at least 90% of phones; kill switch tested.
**Needs Richard:** approve the release.
