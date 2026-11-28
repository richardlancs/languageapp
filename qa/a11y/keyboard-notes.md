## Keyboard-only walkthrough (Chrome desktop, `keyboard.spec.ts` plus manual reading of the flows)

Method: Tab through each page, check every stop shows a focus indicator (outline or box-shadow), check for traps and for
focus position after navigation; sign up, onboard and reach Today with Tab, Space and Enter only.

| Check | Result |
|---|---|
| Skip link | First Tab stop is "Skip to content". Pass. |
| Focus indicator on every Tab stop (welcome, signup, onboarding, today, practice, progress, speak, reports, account, billing, privacy, drill) | All stops have a computed outline or shadow. Pass. |
| Focus traps | None: Tab cycles back to the browser chrome on every page. Pass. |
| Sign up -> onboarding -> mic check -> Today by keyboard | Completes (radio cards by Space, Continue by Enter). Pass. |
| Record with Space on the Record button, stop with Enter/Space | Works in drill, session, free speech, conversation (covered by the mock e2e). Pass. |
| Focus after an onboarding step change (Continue) | Falls to `<body>`; the next Tab starts at "Skip to content" again. Open, P2 (BUG-A11Y-2). |
| Focus after a client-side route change from the nav (Today -> Progress) | Stays on the nav link; no route announcement, no focus move to the new `<h1>`. Open, P2 (BUG-A11Y-3). Results screens do move focus to the heading and announce (ResultsView.tsx:80-83). |
| `document.title` per route | Always "Clearspeak" (WCAG 2.4.2). Open, P2 (BUG-A11Y-4). |
| `<html lang>` follows the locale switcher | Yes (en, zh-Hans, zh-Hant, ja, ko, vi, hi). Pass. |
| Dialogs / modals | None exist (0 `dialog`/`role=dialog`); account deletion uses an inline confirm. Nothing to trap-test. |

Not done: screen reader pass (VoiceOver/NVDA) and Switch/voice control; both need a person. Touch target size at 360 px was only checked through axe `target-size` (not in the WCAG 2.1 tag set, so not run).
