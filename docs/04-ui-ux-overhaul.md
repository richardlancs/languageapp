# UI/UX overhaul (Director view)

Status: plan for Richard's review. Docs only; no app code changed.

## Core idea

**One primary action per screen, a response the instant you touch it, and feedback that is calm and specific.**

The product already works end to end. What it does not yet do is *feel* like a coach. The recorder shows a spinner while it scores, almost every page loads behind a spinner, the score appears all at once as a static number, the type is Inter with emoji used as icons, and the session ends on a table of numbers. For a learner who is nervous about their accent, every one of those moments reads as "the machine is judging you." The overhaul fixes the feel without changing what the app does: tighter tokens and identity, a motion system with rules, a practice loop that answers in under 100 ms, score feedback that is chunked and animated so changes are seen, forms and onboarding that ask less, and a gentle daily habit.

This plan applies the design tips Richard saved (source list in Appendix B) to the real screens of this app. Tips that do not fit are listed in Appendix A with the reason.

## Where it slots

```
Phase 5  Release candidate  ─────────────────────────────────────────────►
          │  UI/UX overhaul (this doc), P5-UX-1 .. P5-UX-11
          │  starts with Phase 5, must land before:
          │    • P5-QA-2 moderated usability sessions   (test the new UI, not the old one)
          │    • P5-CON-1 translation review            (reviewers read final copy once)
          │    • P5-BIZ-1 store screenshots             (screenshots show the final UI)
          ▼
Phase 6  P6-FE-1 takes the beta's findings on the new UI
```

**Why alongside Phase 5 and not a phase of its own:** nothing here needs infrastructure Phase 5 builds. It needs only the Phase 1 to 4 app, which exists. It does block three Phase 5 components that put the UI in front of people, so it has a hard finish line: the day P5-QA-2 sessions start.

**IDs:** `P5-UX-n`. They do not collide with the IDs in the Phase 5 plan (PR #31).

## Who these screens serve

Every component's done definition is checked against this audience, not a generic one:

- **First languages:** Mandarin, Cantonese, Japanese, Korean, Vietnamese, Thai, Tagalog, Hindi and others. UI locales today: en, zh-Hans, zh-Hant, ja, ko, vi, hi. Thai and Tagalog speakers use the English UI but can see L1 tips that mention their language.
- **Mixed-script text on one screen:** an English target sentence, IPA (`--font-phonetic`), and a tip in the learner's UI language. Han characters must render with the right regional glyphs (a Japanese tip must not use Chinese glyph forms), Thai has no spaces between words, Vietnamese stacks diacritics, Devanagari needs taller lines.
- **Anxiety about being judged.** Lead with what went well; never a wall of red. Every sound the app plays matches something highlighted on screen, and every visual verdict has a text label and a sound to compare, so no learner depends on one channel (audio + visual redundancy).

## What exists today (grounding)

| Area | Today | Files |
|---|---|---|
| Tokens | Warm off-white page `#FAFAF7`, cool teal brand `#0B6B6B`, orange record `#C2410C`, verdict colours with tinted backgrounds. Already follows "warm page, cool accent". One card shadow. `--motion-fast` 120 ms, `--motion-base` 200 ms, one easing curve, zeroed under reduced motion. Tap minimum 44 px, record button 88 px | `web/design/tokens.json`, `tokens.css` |
| Type | Inter first in every stack, then Noto per script, then system CJK fonts. Inter is not self-hosted, so most devices fall back anyway and the look varies by device. Per-locale stacks in `app.css` | `web/app/src/styles/app.css:28-40` |
| Loading | `Spinner` in 17 files (24 uses), including Today, Practice list, Progress, Session, Session summary, Results, Pricing. One skeleton, in the recorder | `components/ui.tsx:111`, `practice/TakeRecorder.tsx` |
| Record button | Spinner replaces the glyph while uploading and scoring; `●` and `■` text glyphs as icons | `recorder/RecordButton.tsx:46` |
| Icons | Emoji and text glyphs: 🔥 streak, 🐢 slow playback, 💬 coach, ▶ play, ✓ | `progress/Progress.tsx:190`, `results/ResultsView.tsx:212-221`, `results/CoachText.tsx:109` |
| Score | Static `NN / 100` with an aria-live announcement | `results/ResultsView.tsx:150` |
| Session end | "Session complete. Nice work!" plus a stats table | `session/SessionSummaryPage.tsx` |
| Sign-up | Welcome ("Get started") → "Create your account" form → onboarding. An account is required before the first sentence | `auth/Welcome.tsx`, `auth/SignUp.tsx` |
| Streak | Server computes `current_days` and `best_days`; calendar on Progress; Web Push reminders with a settings page | `progress/Progress.tsx:182`, `reminders/` |
| Native apps | Capacitor shells wrap the same web build, so web motion and CSS work in the iOS and Android apps; haptics need the Capacitor plugin | `mobile/` |

## Screens in scope

Short names used in the component table:

| Name | Routes |
|---|---|
| **Practice** (record) | `/practice/:itemId`, `/session/:id`, `/offline/:itemId`, `/speak/free/:itemId` |
| **Results** (score and feedback) | `/practice/:itemId/result/:attemptId`, results inside a session |
| **Summary** | `/session/:id/summary` |
| **Lessons** | `/today`, `/practice`, `/speak` |
| **Onboarding** | `/onboarding/*`, `/placement` |
| **Sign-in** | `/welcome`, `/signup`, `/login` |
| **Paywall** | `/pricing`, `/account/billing` |
| **Settings** | `/account`, `/account/privacy`, reminder settings |
| **Progress** | `/progress`, `/reports` |

---

## Components

All components start at once. One short contract step comes first, the same rule as Phase 0: on day one P5-UX-1 and P5-UX-3 publish the **names** of the new tokens (colours, type, radius, motion durations and easings) in one PR, so every other component builds against names that will not change while the values are still being tuned.

**File ownership** (concurrent agents never share a file): `web/design/tokens.json`, `tokens.css` and `web/app/src/styles/app.css` belong to P5-UX-1. New UI strings go into one staging file per component (`web/app/src/i18n/staging/ux-n.en.json`, the pattern the app already uses) and the integration step merges them into `en.json` and the locale files. Each component owns the CSS modules of the screens it changes; where two components touch one screen, the table names who owns the file and the other hands over a patch.

| ID | Component | Screens | Depends on | Done when | Needs Richard |
|---|---|---|---|---|---|
| P5-UX-1 | Visual identity and tokens ("unslop" pass) | All | — | Tokens published; the checklist below passes on every screen; Richard picked one of two directions | **Pick a direction; pick a typeface (D-UX-2)** |
| P5-UX-2 | Multilingual type and text wrapping | All, esp. Results, Onboarding, Lessons | UX-1 names | Screenshot set in all 7 UI locales plus a Thai L1 tip shows no broken line, wrong glyph form or clipped diacritic | — |
| P5-UX-3 | Motion system | All | UX-1 names | Timing table in tokens; every animation in the app uses a token; reduced-motion test passes | — |
| P5-UX-4 | Practice loop speed (client) | Practice, Results, Lessons | UX-3 | Press feedback < 100 ms; no spinner on any whole page; next item preloaded | — |
| P5-UX-5 | Screen latency budget (API) | Lessons, Progress, Summary, Paywall | — | p95 under 150 ms server time for every screen's first call; no N+1 queries | — |
| P5-UX-6 | Feedback and score presentation | Results, Summary, Practice | UX-3, UX-4 | Usability: 5 of 5 learners name the sound to fix next; score change between takes is noticed | **Approve "end on a win" (D-UX-5)** |
| P5-UX-7 | Sign-in, onboarding and forms | Sign-in, Onboarding, Settings, Paywall | UX-1 names | First sentence spoken in under 90 s from first open; zero errors shown while typing a valid value | **Decide guest first take (D-UX-1)** |
| P5-UX-8 | Habit and streak system | Lessons, Progress, Summary, Settings | UX-6 (Summary hand-off) | Three-question check written and passed; forgiveness live; reminders sent only when at risk; day-7 retention read out from the beta | **Approve the streak rules (D-UX-4)** |
| P5-UX-9 | Navigation and information architecture | Lessons, Paywall, Settings, Progress | UX-1 names | One primary action per screen (audit table); at most 5 bottom-bar items; next lesson visible without scrolling | — |
| P5-UX-10 | Accessibility and contrast audit | All | UX-1, UX-2, UX-3 | WCAG 2.1 AA on every text token pair (checked in CI); axe clean on every route; screen reader walk-through of the core loop | — |
| P5-UX-11 | Design QA loop | All | runs throughout | Screenshot every route in CI; every UX PR carries a critique, an accessibility review and a copy review | — |

### P5-UX-1 Visual identity and tokens ("unslop" pass)

**Scope.** The app is not a purple-gradient template, so most "unslop" items are already fine. This pass keeps the good parts (warm page, cool teal accent, orange record button, one quiet shadow) and fixes the rest.

- **Typeface (D-UX-2).** Swap Inter for a Latin face with character that pairs well with Noto CJK, and **self-host** it so the app looks the same on every device. Keep system and Noto fonts for CJK, Thai and Devanagari (a self-hosted CJK font is several megabytes). Keep `--font-phonetic` for IPA.
- **Icons, not emoji.** Replace 🔥 🐢 💬 ▶ ✓ ● ■ with one SVG icon set (one stroke width, one corner style). Emoji render differently per platform and font, and in CJK fallback fonts they shift the baseline.
- **Radius rule.** Inner radius = outer radius − padding (for example a 20 px card with 12 px padding holds 8 px chips). Add `--radius-*` pairs that follow it.
- **Buttons** (Sign-in, Paywall, Results "Next"): at least 44 px tall (`--size-tap-min`), full pill, near-black or brand fill, not pure black; pressed state scales to 0.97; at most one small "signal" dot for an unseen item; a trailing arrow that turns on hover over 350 ms (desktop only).
- **Colour.** Keep "warm page, cool accent". The record button is the one warm accent on purpose (it is the thing that stands out, Von Restorff). No gradient backgrounds, no glows, no glass, no coloured card borders.
- **Cards that differ.** Lessons and Speak hub cards are not identical tiles: the next recommended item is larger, the rest are compact rows.
- **Copy and labels.** No all-caps labels, no headline badge ("NEW"), no stat banner on Welcome, no "1-2-3 steps" strip, no fade-in on every section.
- **Brand surface.** Custom favicon, app icon, Open Graph and meta tags for `web/app` and `web/site`.

Two directions shown as before/after screenshots of Practice, Results and Lessons; Richard picks one.

**Done when:** token names published on day one; a checklist (each bullet above, pass or fail per screen) committed with screenshots; no emoji or text glyph used as an icon anywhere in `web/app/src` (a lint rule or a grep check in CI); the chosen font is self-hosted with `font-display: swap` and adds at most 60 KB (WOFF2, Latin subset).

### P5-UX-2 Multilingual type and text wrapping

**Scope.** Mixed scripts on one screen, done right.

- **`lang` on every span of a different language.** The English target sentence carries `lang="en"`, tips carry the UI locale, L1 example words carry the L1. This is what makes the browser pick Japanese rather than Chinese glyph forms for the same Han character, and use the Thai word breaker.
- **Line breaking.** `line-break: strict` for CJK; `word-break: auto-phrase` for Japanese where supported (falls back to normal); `text-wrap: balance` on headings and the drill prompt; `text-wrap: pretty` on body text; `overflow-wrap: anywhere` only on user content such as email addresses. Never break inside an IPA transcription or a phone chip.
- **Line height per script.** `--line-height-cjk` (1.75) already exists; add values for Thai and Devanagari, and check Vietnamese stacked diacritics are not clipped in buttons and chips.
- **Font fallback order** per locale reviewed so the self-hosted Latin face from P5-UX-1 is used for English text and digits, and the native-script face for everything else.
- **Numbers.** All counts and scores go through `Intl.NumberFormat` for the UI locale, so long numbers are chunked the local way (for example `1,240` in English).
- **Length stress test.** The longest string per key across locales must fit buttons and chips at 320 px width.

**Done when:** a screenshot set of Practice, Results, Lessons, Onboarding and Paywall in en, zh-Hans, zh-Hant, ja, ko, vi and hi (plus Results with a Thai L1 tip) at 375 px and 1280 px shows no orphaned single character on a line, no wrong regional glyph, no clipped diacritic and no overflow; a unit test asserts every rendered target sentence and tip has a `lang` attribute.

### P5-UX-3 Motion system

**Scope.** One table that every animation obeys, published as tokens.

| Use | Duration | Easing | Example |
|---|---|---|---|
| Press feedback | 0 ms to start, 100 ms max | ease-out | Button scale 0.97, record ring |
| Small state change | 120 ms (`--motion-fast`) | ease-out | Toggle, chip select, verdict colour |
| Element enters or moves | 200 to 250 ms (`--motion-base`) | slow in, slow out | Word expands to phones, card to page |
| Big, rare moment | up to 500 ms | ease-out with a slight overshoot | Session-complete celebration, new best score |
| Stagger between siblings | 20 to 30 ms each, whole group under 300 ms | — | Phones of a word appear left to right |

Rules:

1. **Frequency of use.** The more often a learner sees something, the less it moves. The record button and "Next" (seen 100 times a day) get press feedback only. Rare moments (end of session, a sound mastered) get the exaggerated treatment.
2. **Under 300 ms** for anything the learner waits on; up to 500 ms only for celebration that does not block input.
3. **Interruptible.** Every animation can be cut off by the next tap; no input is blocked while something animates.
4. **Origin aware.** Things grow from where they were tapped (the word grows into its phone list; the lesson card becomes the drill page using the View Transitions API, with a plain cut as fallback).
5. **Common fate.** A word's phones move as one group when the word opens or closes.
6. **Reduced motion.** Under `prefers-reduced-motion`, movement becomes an instant change or a short cross-fade; the odometer shows the final number; nothing loops.
7. **Haptics in the native shells** (Capacitor Haptics): a light tap on record start and stop, a success pattern at session end. None on the web except where the platform supports it.

**Tooling.** CSS transitions and the Web Animations API first, because the Capacitor shells run the same web build. Add Motion for React only if a pattern needs spring physics, after a licence and bundle-size check. Treat the sites in Appendix B, group M, as pattern references, not dependencies.

**Done when:** the table is in `tokens.json`; a lint or grep check finds no hard-coded `ms` duration outside tokens in `web/app/src`; an e2e test with reduced motion emulated finds no running animation on any route; every animated element accepts a tap mid-animation (e2e).

### P5-UX-4 Practice loop speed (client)

**Scope.** Practice, Results and Lessons feel instant.

- **Press state before the finger lifts** (`:active` and `pointerdown`), with haptics in the native shells. Target: visible response within 100 ms of touch, measured.
- **Record button morphs** instead of swapping in a spinner: idle → recording (live level ring) → uploading → scoring, as one shape changing, with a text status under it.
- **Visibility of system status.** Scoring shows stages ("Uploading", "Listening to your sounds", "Writing your tip") with a determinate bar that speeds up at the end and never sits at 99%. Anything over 1 s says what is happening.
- **No loader for waits under 300 ms**; skeleton screens, not spinners, for whole pages (replace every page-level `Spinner` with a per-screen skeleton). Keep a small spinner only inside a button.
- **Visual stability.** Skeletons match final layout exactly so nothing jumps when data arrives (CLS under 0.05).
- **Optimistic UI.** Mark an item done, toggle a reminder, change a setting: update the screen at once, roll back with a message if the server says no.
- **Preload the likely next screen.** While the learner reads Results, fetch and decode the next item and its reference audio; start loading on `pointerdown` of a lesson card, not on click.
- **Images** (articulation diagrams, avatars): blurred placeholder, lazy-load below the fold.

**Done when:** an e2e performance test on a throttled mid-range phone profile measures press-to-visual-response under 100 ms on record, next, play and every lesson card; tapping "Next" on Results shows the next drill with its audio playable in under 300 ms when preloaded; no route renders a page-level spinner; CLS under 0.05 on every route.

### P5-UX-5 Screen latency budget (API)

**Scope.** The client can only be as fast as the first call each screen makes. Owner: backend. Profile the calls behind Today, Practice list, Progress, Reports, Session summary and Pricing:

- Find and remove N+1 queries (load related rows in one query).
- Add indexes on columns these screens filter and sort by.
- Cache rarely-changing data (item bank metadata, prices, locale config) with explicit invalidation.
- Paginate long lists; return only the fields a screen shows.

**Done when:** a query-count test per endpoint guards against N+1 regressions; p95 server time under 150 ms for each screen's first call at the Phase 3 load-test traffic; findings and fixes recorded in `docs/runbooks/`.

### P5-UX-6 Feedback and score presentation

**Scope.** Results, Summary and the moment between takes.

- **Chunked feedback.** Sentence → tap a word → its phones; never more than the top one or two corrections at once (the existing rule, kept). Phones grouped by syllable.
- **Reward early, punish late.** Show what went well first and animate it in; corrections appear after, calmly. During recording, show only encouragement (level ring, elapsed time), never a live error.
- **Odometer score.** The overall score rolls from the previous take's score to the new one (digits in a tabular-figures face so they do not shift). The aria-live text announces the final number once.
- **Change blindness.** On "Try again", phones whose verdict changed flash their new state briefly so the learner sees what improved; unchanged phones stay still.
- **Redundancy gain.** When a reference or the learner's take plays, the word and phone being heard are highlighted in time with the audio. Every verdict colour also has a text label and a pattern (keep the existing stripes).
- **Direct manipulation.** Drag along the waveform to replay a piece of your take.
- **Secondary action.** Coach text streams in after the score, under it, never pushing it down (reserve its space).
- **Peak-end rule.** The session ends on a high point: a short celebration on Summary that names the sound that improved most (one sentence, not a table), then the details. **D-UX-5:** ask the engine to make the last item of a session one the learner is likely to pass. That is a small learning-engine change; the engine owner implements it.
- **Exaggerate key moments only:** first time a sound reaches "good", a new best score, session complete. Nothing else celebrates.
- **Undo.** "Skip this item" and "delete this take" show an undo toast instead of a confirmation dialog. Toasts stack newest on top.

**Done when:** in P5-QA-2's moderated sessions (or a 5-learner pre-test if this lands first), 5 of 5 learners can say which sound to fix next and 4 of 5 notice what changed between two takes without being asked; with reduced motion on, Results shows final states with no movement; timing of the word highlight is within 50 ms of the audio (unit test on the alignment data).

### P5-UX-7 Sign-in, onboarding and forms

**Scope.** Ask for less, ask later, and never scold someone mid-word.

- **"Continue", not "Register" (D-UX-1).** Recommended: let a new learner pick their language and say one sentence before creating an account ("No account needed to try"). The account is asked for after the first result, framed as "Save your progress". This needs a guest attempt on the server (a short-lived anonymous token, audio not kept). If Richard says no, still rename "Get started" and "Create your account" to "Continue" and move sign-up after the language step.
- **Progressive disclosure.** Onboarding asks only what the first drill needs (L1, then mic check). Goal, accent and optional consents come later, in context, with a default.
- **Inline validation, rewarded early and punished late.** Email shows a check as soon as it is valid; an error shows only on leaving the field or on submit. Password strength fills a shape that closes as you type (closure), instead of a "weak / strong" label.
- **Autofill and short forms.** Correct `autocomplete` and `inputmode` on every field; passkeys or Google and Apple sign-in offered first; the name field stays optional.
- **Connectedness.** Onboarding steps shown as a connected line of dots, with the current one filled.
- **Paywall and Settings forms** follow the same rules (inline validation, no error until done, one primary button).
- **Copy** reviewed with the `design:ux-copy` skill; every changed string goes to P5-CON-1 reviewers once.

**Done when:** in an e2e test, a new learner reaches their first result in under 90 s of scripted interaction; no validation error is shown while a valid value is being typed (e2e on every form); every input has a correct `autocomplete` value (lint); sign-up completion rate is measured in the P5-QA-2 beta.

### P5-UX-8 Habit and streak system

**Scope.** A habit that fits a nervous adult learner, built in this order:

1. **Three questions first** (written in the component's PR): Does it reward the real behaviour (speaking a little every day)? Is the reward tied to real progress, not vanity points? Could it shame or pressure someone anxious about their accent? Points, badges and leaderboards are **not** built: they mean nothing alone, and public comparison of accents works against the product.
2. **One small daily action.** One sentence counts as a day. Today shows a single "Your one sentence for today" action when the day is not done.
3. **Forgiveness before anything else.** A missed day can be repaired by practicing twice the next day, and one freeze per week is given automatically. The rule is computed on the server (the streak lives in `activity.streak`).
4. **Reminder only when at risk.** A push reminder is sent only if the learner has not practiced by their usual time and the streak is alive; never more than one a day; quiet hours respected.
5. **Decide with day-7 retention.** The P5-QA-2 beta reads out day-7 retention with the streak on; the vision target is 35%.

The streak icon comes from the P5-UX-1 icon set (no 🔥 emoji).

**Done when:** the three-question check is in the PR; forgiveness and freeze rules have server tests; a reminder is sent only for at-risk streaks (test with a fake clock); day-7 retention with the streak is reported from the beta.

### P5-UX-9 Navigation and information architecture

**Scope.** Fewer choices on each screen.

- **One primary action per screen** (Hick's law, choice overload). Today: "Start session". Practice list: the recommended item. Results: "Next" (with "Try again" secondary). Paywall: one plan highlighted, the others visible but quieter. Settings: no primary action; grouped lists.
- **Bottom bar at most 5 items** on mobile; Practice and Results hide it (existing rule, kept).
- **Closure peek.** On Today and the Speak hub, the next card is cut off at the edge so the learner sees there is more (illusion of completeness).
- **Fitts's law.** Primary actions in the thumb zone on phones; the record button stays the biggest target on its screen.
- **Banner blindness.** The "why this exercise" chip, offline status and upgrade prompts must not look like an ad: inline, same type, no box with a coloured border.
- **Figure-ground and scrim.** Dialogs (revoke consent, delete my data, sign out) dim the page behind them.
- **Paywall.** No fake urgency; clear price per region; "no card needed" where true.

**Done when:** an audit table lists every route with its one primary action, committed; no route has two buttons styled as primary (e2e check on the button style); the next recommended lesson is visible without scrolling at 375 × 667.

### P5-UX-10 Accessibility and contrast audit

**Scope.** After P5-UX-1, P5-UX-2 and P5-UX-3 change tokens, type and motion, re-prove accessibility.

- A CI test computes WCAG contrast for every text-on-background token pair in `tokens.json`: 4.5:1 for body text, 3:1 for large text and UI parts (icons, borders, focus ring).
- axe on every route, in light theme, at 375 px and 1280 px.
- Touch targets at least 44 × 44 px; focus visible on every control; keyboard-only path through the core loop.
- Screen reader walk-through (VoiceOver on iOS, TalkBack on Android in the native shells) of Practice → Results → Next, checking the odometer and change animations announce once, not per frame.
- Meaning never by colour alone.
- Use the `design:accessibility-review` skill on each screen's screenshot set.

**Done when:** the contrast test passes for every pair and runs in CI; axe reports no serious or critical issue on any route; the walk-through notes are committed with any fixes.

### P5-UX-11 Design QA loop

**Scope.** AI-built UI drifts toward looking like every other app. A self-check loop catches it before merge.

- A Playwright script screenshots every route in "Screens in scope" above at 375 px and 1280 px, in en plus one CJK locale per run (rotating), with reduced motion both off and on.
- Every UX PR attaches the before and after screenshots and three reviews: `design:design-critique` (hierarchy, consistency, the P5-UX-1 checklist), `design:accessibility-review`, and `design:ux-copy` for any changed string.
- Agents also run the project skills in `.claude/skills/` that match the component (table below): `charles-unslop` and `charles-color-analysis` on UX-1 work, `charles-ux-animation` on UX-3 and UX-6, `charles-design-laws` and `charles-design-tips` on UX-9.
- A short brand guide (`web/design/brand.md`) written from P5-UX-1's chosen direction, so every later agent builds to the same rules.

**Done when:** the screenshot script runs in CI and uploads the set as an artifact; the PR template has the three review checkboxes; `web/design/brand.md` exists and P5-UX-1's checklist links to it.

### Design skills in this repo

Six of Charles Liu's design skills are installed project-scoped in `.claude/skills/`, copied unchanged from [LemonFace0309/charles-skills](https://github.com/LemonFace0309/charles-skills) at commit `a24c5f2c54d477c67e5407d49ae6c9da08c7ed80` (checked identical with `diff -r`, and vetted before install: no hooks, no settings, and network calls only to the hosts listed below). Licence: MIT (`.claude/skills/CHARLES-SKILLS-LICENSE`). The `charles-unslop` skill adapts [unslop](https://github.com/heydamir/unslop) by Damir Sokolovsky (@heydamir), and those parts are CC BY 4.0. The credit is in that skill's README and must stay.

| Skill | Use it for | Notes |
|---|---|---|
| `charles-unslop` | P5-UX-1 identity pass; any review of a screen that "looks AI-made" | Pairs with the P5-UX-1 checklist |
| `charles-ux-animation` | P5-UX-3 motion system, P5-UX-6 feedback and score animation | Check its advice against the timing table in P5-UX-3; the table wins |
| `charles-color-analysis` | P5-UX-1 palette, P5-UX-10 contrast audit | Its script runs a local Swift OCR helper and headless Chrome on the Mac |
| `charles-design-laws` | P5-UX-9 reviews (Hick, Fitts, closure and the rest) | Text only |
| `charles-design-tips` | P5-UX-9 reviews, general screen critique | Text only |
| `charles-store-screenshots` | P5-BIZ-1 store listing screenshots, after the overhaul lands | **Costs money per run.** Calls OpenAI image generation (`api.openai.com`, high quality by default) and fal.ai BiRefNet (`fal.run`) for cut-outs, plus Google Fonts. Pass `--quality medium` or set `SHOTS_IMAGE_MODEL` to cut cost. Needs `OPENAI_API_KEY` and `FAL_KEY` from the environment or a `.env`, which is gitignored and must never be committed. Richard approves each paid run |

Do not run `npm` or `pip` installs inside these folders, and do not update them in place. To upgrade, vet a new commit and copy it again.

---

## Decisions waiting on Richard

Each has a recommendation; work continues on the recommendation while it waits.

| ID | Decision | Recommendation | Blocks |
|---|---|---|---|
| D-UX-1 | Can a new learner try one sentence before making an account? | Yes. Guest attempt with a short-lived anonymous token, audio not kept, account asked for after the first result as "Save your progress". Needs a small backend change and counsel's view on guest audio in P5-SEC-2 | P5-UX-7 |
| D-UX-2 | Typeface for Latin text | Pick from two or three self-hosted options shown in P5-UX-1's two directions; licence must allow web and app embedding | P5-UX-1 |
| D-UX-3 | A mascot that reacts to takes (anthropomorphism tip) | Not now. It risks feeling childish for adult professionals and adds art cost; revisit after the beta | — |
| D-UX-4 | Streak rules | One sentence counts as a day; repair a missed day by practicing twice next day; one automatic freeze a week | P5-UX-8 |
| D-UX-5 | End each session on an item the learner is likely to pass | Yes, as a soft rule in the engine (last item only) | P5-UX-6 (Summary celebration still ships without it) |

Also: pick one of the two visual directions in P5-UX-1.

---

## Appendix A: Tips that do not fit, and why

| Tip | Why it is skipped or limited |
|---|---|
| Menu aim | No nested hover menus in this app |
| Elevation when dragging | Nothing is dragged and dropped |
| Inertial scrolling, rubber banding | The platform already does it; do not re-implement |
| Squash and stretch, arcs, anticipation, follow-through, solid drawing | Cartoon principles; only a trace is used (a slight overshoot at session end). Full use would clash with "calm" |
| Points, badges, leaderboards | Fail the three-question check in P5-UX-8; leaderboards compare accents publicly |
| Mascot (anthropomorphism) | Deferred, see D-UX-3 |
| Materiality "with a reason" | Applied only as the one card shadow; no skeuomorphic textures |
| Monospace so characters morph (continuity) | Only used for the odometer digits (tabular figures), not for body text |
| Two-button hero, headline badge, stat banner, 1-2-3 steps, italic serif accent, purple gradient, glass, glows, gradient backgrounds, coloured card borders, restyled default shadcn | "Avoid" items. The app has none of the first set today except where P5-UX-1 lists a fix; it does not use shadcn |
| Copying components from Motion Primitives, Watermelon UI, Coconut UI, Backlit UI, anime.js | Used as pattern references only. The app uses CSS modules, not Tailwind, so most of those components do not drop in; any copied code needs a licence check first |

## Appendix B: Source tips

Grouped by the Instagram post Richard saved (creator handle, short title). Summaries only.

| Group | Creator, post | Tips used here | Where |
|---|---|---|---|
| A | bendoescareer, "19 more UI principles" | visual stability, shared element transition, chunking numbers, direct manipulation, undo, odometer, skeletons, scrim, shape morphing, illusion of completeness, inline validation, change blindness, progressive disclosure, common fate, system status, toast stacking | UX-2, 3, 4, 6, 7, 9 |
| B | bendoescareer, "19 principles of UX and animation" | exaggerate key moments, origin awareness, staggering, Doherty threshold, Fitts's law, slow in and out, Hick's law, Von Restorff, under 300 ms, interruptible, secondary action, frequency of use, peak-end | UX-1, 3, 4, 6, 9 |
| C | samro_ai, "19 UI animation rules" | 400 ms response, 100 to 500 ms motion range, do not animate things used 100 times a day | UX-3, 4 |
| D | freddie.builds, "make every app feel fast" | optimistic UI, 100 ms press response, pressed state before lift, no loader under 300 ms, skeleton not spinner, preload next, blur-in images, honest progress bar, explain waits over 1 s, load on tap | UX-4 |
| E | samro_ai, "app is slow" | N+1 queries, indexes, caching, lazy images, optimistic UI | UX-4, 5 |
| F | millee.md, "20 ways to unslop AI designs" | the full list | UX-1, 2, 3, Appendix A |
| G | charles.unemployed, colour rule and password techniques | warm page and cool accent, reward early and punish late, inline validation, chunking, closure, continuity, redundancy gain, materiality, anthropomorphism | UX-1, 6, 7, Appendix A |
| H | mahthirgunjon, "6 UX laws" | closure peek, figure-ground, banner blindness, Parkinson's law, connectedness, choice overload | UX-7, 9 |
| I | agenticmatt, one primary action per screen | the core idea | Core idea, UX-9 |
| J | metic.studio_official, "one button change worth $300M" | "Continue" not "Register", button details | UX-1, 7 |
| K | app.launchpad, gamification | three questions first, streak order, day-7 retention | UX-8 |
| L | thenickcornelius, AI-built sites look the same | brand guide, proven motion, design library, screenshot self-check | UX-3, 11 |
| M | bendoescareer, "five websites" | Motion Primitives, Watermelon UI, Coconut UI, Backlit UI, anime.js as references | UX-3, Appendix A |

**Gated material not collected.** Four of these creators offer a skill file or cheat sheet only to people who comment on the post or send a DM on Instagram. That was not done for this plan. Richard can request them himself if he wants them. Any such skill or file should be read and vetted before it is installed or given to an agent.
