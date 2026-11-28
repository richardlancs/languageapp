# Browser / device matrix (P3-QA-1)

Date of run: 2026-11-28, macOS (arm64), Playwright 1.65.1. "Tested" means a suite actually ran and passed; nothing is inferred.

| Browser | Version | Method | Status | What ran |
|---|---|---|---|---|
| Chrome desktop (macOS) | 158.0.8127.37 (installed, Playwright `channel: chrome`) | Playwright, fake mic | Tested | Mock e2e, 10 tests (core loop, scoring failure, WS fallback, sign-up/log-in, placement + session + summary, free speech streaming, conversation, pricing/checkout, privacy/DSAR, locale switch) at desktop: 10/10 passed. axe scan of 55 page-states + keyboard walkthrough. |
| Chrome, Pixel 7 emulation at 360x780 (touch, mobile UA) | same binary | Playwright device emulation | Tested (emulation only) | Same 10 tests: 10/10 passed. axe at 360 px. Not a real Android device. |
| Edge desktop | n/a | none | Not tested: not installed on this Mac (`/Applications` has no Microsoft Edge). Same Chromium engine as Chrome, so risk is low; still needs one real run. |
| Firefox desktop | n/a | none | Not tested: browser not installed; Playwright Firefox build not installed and not downloaded. Enable with `PW_ALL_BROWSERS=1 pnpm e2e` once installed (config already has the project). |
| Safari desktop | n/a (Safari.app exists in /Applications) | none | Not tested: Playwright WebKit build not installed (not downloaded) and Safari cannot be driven without `safaridriver --enable`, which needs admin and a person. Highest-risk engine for recording (MediaRecorder codec, AudioContext resume, autoplay). |
| iOS Safari | n/a | none | Not tested: no device or simulator run in this pass. Risks: mic permission per origin, `getUserMedia` needs HTTPS or localhost, audio autoplay, 100vh and safe areas. |
| Android Chrome | n/a | none | Not tested on a device; only the Pixel 7 emulation above. |

## Reproduce
```sh
cd web/app && pnpm install && pnpm e2e          # chrome + chrome-mobile projects
PW_ALL_BROWSERS=1 pnpm e2e                      # adds firefox and webkit when installed
cd ../../qa/a11y && pnpm install && A11Y_NO_FAIL=1 pnpm test && pnpm report
```

## Result summary
```
pnpm e2e  ->  20 passed (1.8m)    [chrome 10, chrome-mobile 10]
```
