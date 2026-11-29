# ClearSpeak mobile shells (Capacitor)

iOS and Android projects that wrap the same web app as `web/app` (the PWA). They add a native shell,
the microphone permission prompts and a local daily reminder. Scoring, drills and the offline queue
are the web app's; there is no separate mobile UI code here.

```
mobile/
  capacitor.config.ts   appId app.clearspeak.mobile, webDir ../web/app/dist
  ios/                  Xcode project (Swift Package Manager, no CocoaPods)
  android/              Gradle project (open in Android Studio)
```

Status: both projects are generated and `cap sync` runs. They have NOT been compiled or run: this
machine has neither Xcode nor the Android SDK. Everything below "Build" is untested on a device.

## Prerequisites

- Node 22+ and pnpm. `cd mobile && pnpm install`.
- iOS: a Mac with full Xcode (16 or newer) and an Apple Developer account for device builds.
- Android: Android Studio (current stable), JDK 21 (bundled with Studio), an emulator or a phone.

## Build

```sh
cd mobile
pnpm sync          # builds web/app, then copies dist into ios/ and android/ (cap sync)
pnpm open:ios      # opens ios/App/App.xcodeproj in Xcode
pnpm open:android  # opens android/ in Android Studio
```

Re-run `pnpm sync` after every change to `web/app` or to `capacitor.config.ts`. Then run from Xcode
(scheme `App`, a simulator or a device) or Android Studio (`app`, the green Run button).

### Where the web app gets its API

The web app calls the API on its own origin (`/v1/...`, cookie session, WebSocket on the same host).
Inside the shell the origin is `capacitor://localhost` (iOS) or `https://localhost` (Android), which
serves only the bundled files. So until the web app gets a configurable API base URL (and the API
allows credentialed CORS and `SameSite=None` cookies for those origins), use hosted mode:

```sh
CLEARSPEAK_APP_URL=https://app.example.com pnpm exec cap sync
```

The webview then loads the hosted build, which is same-origin with the API. Offline drills still work
in the shell because the service worker of that origin caches the pack. This is the main thing to
settle before a store release.

## What you set up yourself

These need accounts or secrets that must never be committed (see the repo `.env` rules).

iOS (Xcode, target `App`, "Signing & Capabilities"):
- Team and a unique bundle id (change `appId` in `capacitor.config.ts`, then `pnpm sync`).
- Capability "Push Notifications" and an APNs key (`.p8`) from the Apple Developer portal, uploaded
  to the push sender, once the backend's APNs port is wired to real credentials. Local reminders do
  not need it.
- Capability "Sign in with Apple" (needs the same bundle id as `OAUTH_APPLE_CLIENT_ID`). The web app
  has no native Apple sheet yet; the backend accepts its identity token at `POST /v1/auth/apple/native`.
- App Store privacy answers: microphone audio is processed to score pronunciation; training use is
  opt-in.

Android (Android Studio):
- A signing key (Build > Generate Signed Bundle). Keep the `.jks` outside the repo; `*.jks` and
  `*.keystore` are git-ignored here.
- Firebase project for FCM: download `google-services.json` into `android/app/` (git-ignored) and add
  the Google services Gradle plugin. Local reminders do not need it.
- Change `applicationId` in `android/app/build.gradle` together with `appId` if you do not own the id.

## Native permissions already set

- iOS `ios/App/App/Info.plist`: `NSMicrophoneUsageDescription`.
- Android `android/app/src/main/AndroidManifest.xml`: `RECORD_AUDIO`, `MODIFY_AUDIO_SETTINGS`,
  `POST_NOTIFICATIONS`; notification icon `res/drawable/ic_stat_clearspeak.xml`.
- The microphone prompt appears on the first Record tap (WebView `getUserMedia`). On Android 13+ the
  notification prompt appears when the learner switches on "Remind me to practice".

## Reminders

`@capacitor/local-notifications` is installed. When the web app runs inside a shell it asks for
notification permission, schedules one repeating local notification at the chosen time, registers the
device with `POST /v1/devices`, and stores the opt-in and time with `PUT /v1/me/reminders`. In a
browser the same switch uses Web Push instead. The shells register a placeholder token (`local-...`),
so the server cannot yet push to them; the local notification fires regardless of whether reviews are
due. Replace it with the APNs/FCM token (for example with `@capacitor/push-notifications`) when those
senders have credentials.

## Checks to do on the first real build

1. Mic prompt, record, stop: the take is scored on the server.
2. Airplane mode: the saved drills open, a take queues, it scores after reconnect.
3. Reminders: switch on, accept the prompt, set a time two minutes ahead, background the app.
4. `window.Capacitor.Plugins.LocalNotifications` exists in the webview (web inspector / chrome://inspect).
   If it does not, import `@capacitor/local-notifications` in `web/app` and use it directly.
