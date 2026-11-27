# Section brief: Mobile (future, Phase 4)

Not in scope now. This note lists what every team does today so mobile is cheap later.

## Keep mobile-ready now

- **API:** all features through the versioned REST + WebSocket API; no web-only server rendering of logic. Token auth works without cookies (for native clients) alongside cookie auth for web.
- **Auth:** Apple Sign-In supported from Phase 1 (required on iOS if other social logins are offered).
- **Audio:** the backend accepts the formats iOS and Android record natively (AAC/M4A, Opus), not only WebM.
- **Engine:** keep `crates/engine` and `crates/speech` free of server-only dependencies where possible, so they can compile for iOS/Android (via UniFFI bindings) for offline drills.
- **Models:** keep a small INT8 acoustic model variant that could run on-device (ONNX Runtime Mobile or Core ML) for first-pass offline scoring.
- **UI:** design system tokens shared; web app is a PWA in the meantime.

## Likely Phase 4 shape

Native shells (Swift/Kotlin, or a cross-platform framework, decided then) over the same API; offline drill packs; push notifications for review reminders; on-device first-pass scoring with server re-score when online.
