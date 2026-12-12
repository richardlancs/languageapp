# 07 · Validation report

Branch `claude/project-thread-38fvu4`, commits `f268c9a…` (research and direction) through the final pass. All
numbers here were measured in this cloud container against the **mock backend** (Prism + the repo's Vite mock
plugin). Nothing was measured against production, and none of it is field data from real users.

## 1. Automated checks

| Check | Result |
|---|---|
| TypeScript (`pnpm typecheck`) | Clean |
| ESLint (`eslint .`) | Clean |
| Unit tests (`vitest run`) | 52 files, **370 / 370 pass** (365 before; new palette tests) |
| Locale check (`scripts/check-locales.mjs`) | OK, 1,144 keys in 7 locales (new copy written for all 7) |
| Contrast (`check-contrast.mjs` + `contrast.test.ts`) | 125 / 125 pairs pass in light and dark; no hard-coded colours |
| Mock e2e, Chrome desktop + 360 px mobile (56 tests) | **49 pass, 2 skipped, 5 fail** (see below) |
| axe-core, tags wcag2a/2aa/21a/21aa/**22aa**, all impacts | **0 violations** on 16 states × 2 viewports (32 checks), incl. landing, auth, onboarding, all app routes, 404 and the open command palette |

e2e failures, explained:
- `lessons.spec.ts:129` and `phase2-session.spec.ts:27` (×2 projects) **also fail on `main`**. I ran the same specs
  on a clean `main` worktree: the mock always reports 42 previous attempts and a 9-day best streak, so Today never
  shows the new-learner layout these tests expect. This is a mock-data problem that predates the redesign; not fixed
  here (changing mock semantics is out of scope).
- `phase3.spec.ts:147` (mobile) failed once with Playwright's "Response has been disposed" in the test's own route
  handler during a reload; it passed 2/2 on rerun and passed in the earlier full mobile run. Flaky test harness, not
  an app failure.
- Firefox and WebKit projects were **not run** (only Chromium is installed in this container).

e2e changed only where the UI intentionally changed: helpers reach Courses/Practice through Learn and its tabs; the
manifest theme colour; the language switch is in the rail or the phone top bar; button labels are read without
their `<kbd>` hint. New e2e: palette Enter on Today opens the chosen item; `G P` and `?` shortcuts.

## 2. Performance (lab, not field)

Method: `vite preview` of the production build, cold load, Chromium via CDP with 4× CPU throttling and a
1.6 Mbps / 150 ms network profile; LCP/CLS from PerformanceObserver. Scripts: `perf.cjs`, `inp.cjs` (kept outside
the repo, described here).

| Route | Viewport | LCP before → after | CLS before → after | JS transferred before → after |
|---|---|---|---|---|
| /welcome | desktop | 2,528 → **1,752 ms** | 0 → 0.001 | 192 → 146 kB |
| /welcome | mobile | 2,044 → **1,632 ms** | 0.001 → 0 | 192 → 146 kB |
| /login | desktop | 1,568 → **1,324 ms** | 0 → 0 | 192 → 141 kB |
| /login | mobile | 1,868 → **1,272 ms** | 0 → 0 | 192 → 141 kB |

- Build: one 648 kB (197 kB gzip) bundle → entry 459 kB (144 kB gzip) + route chunks. three.js is a separate
  563 kB (140 kB gzip) chunk loaded only on `/welcome`, after first paint and idle, only with WebGL2; the LCP numbers
  above are measured before it loads (the headless run had no GPU path and kept the poster), so they show the text
  LCP, not the cost of the 3D download.
- Interaction latency (Event Timing, worst event per interaction, 4× CPU throttle, signed in): open palette 56 ms,
  typing in palette 32 ms, close 24 ms, rail → Learn 24 ms, tab → Practice 16 ms, `G P` 56 ms. All under the
  200 ms INP target. This is a lab proxy, not INP from real users.
- Drill open after a tap (mock e2e timing test): ~90 ms. A regression to ~800 ms (a per-page Suspense boundary)
  was caught by this test and fixed.
- Not measured: 3D frame rate on real GPUs (the container renders WebGL in software via SwiftShader, so frame times
  there mean nothing), memory over long sessions, real-device INP.

## 3. Responsive

Signed-in sweep at **320, 375, 390, 430, 768, 1024, 1440, 1920** over welcome, login, four onboarding steps and nine
app routes: one horizontal overflow found (Account's language select at 320 px) and fixed; **0 after**. Landing has
its own phone/tablet/portrait layout (sculpture above, copy panel below) rather than a shrunk desktop.

## 4. Usability criteria vs baseline (from `04-strategy-and-direction.md` §5)

| Criterion | Target | Result |
|---|---|---|
| Recommended practice obvious on Today | 1 primary | **Met**: one `.btn.primary`; the five repeated "Start lesson" buttons are now quiet except the recommended one. The engine's 10-minute session is still a secondary link (see recommendations). |
| Start practice | 1 click or Enter | **Met** (Enter starts the primary when nothing else has focus) |
| Reach any sound/item | ≤ 4 keystrokes | **Met** on desktop (`/`, two letters, Enter); IPA symbols (θ, ɪ…) now find drills |
| Results readability at 390 px | verdict, word, fix, actions above the fold | **Partly**: verdict, counts and actions are above the fold; the sound chips start near the fold on a 844 px tall phone |
| Keyboard core loop | Playwright-verified | **Met** (existing core-loop e2e plus palette/shortcut tests) |
| Accessibility | 0 axe violations | **Met** for automated checks; manual screen-reader pass **not done** |
| Responsive | 0 overflow 320–1920 | **Met** |
| App JS smaller | smaller than before | **Met** (192 → 141 kB on /login) |
| Landing LCP mobile (lab) | ≤ 2.5 s | **Met** (1.63 s) |
| No regression | green | **Met**, apart from the pre-existing mock failures above |

Step counts for journeys are in the UX review below. These are expert walkthroughs by an AI reviewer, **not a study
with real learners**; competitor findings (doc 02) describe other products' users, not ClearSpeak's.

## 5. Independent reviews and what was done

Three subagents reviewed the branch independently (they read code and screenshots and drove the mock app; none
edited files).

**Creative director.** Verdict: right concept, promising draft. Fixed: the /θ/ block now steps forward in ochre with
"said /s/" in scene 03 and turns jade after the tip; blocks grow from the floor instead of cross-fading (no ghosting);
text panels no longer hide the key block (reframed cameras); solid stage header; index readable over the 3D; wider
How-it-works panel; softer ribbon start (less "saw blade"); mobile gutters. Not done: per-scene stills for the
no-WebGL poster; carrying verdict tiles and the bar motif further into the app (loading states, Today focus sounds);
deeper Linear-level recomposition of Speak and Progress. Kept on purpose: graphite primary buttons with Signal blue
for links/focus/selection (documented in 05); the existing product spelling "Clearspeak" in copy.

**UX researcher.** Fixed: the critical bug where Enter in the palette on Today also started Today's lesson; the
headline saying "Most sounds were clear" for 2 of 4; coach text labelled "Coach note (AI)"; measured sounds now come
before the coach note; plain score (no counting animation); link from results Details to strictness; repeated
lesson buttons quieted; palette groups kept together, two-letter queries no longer fuzzy-match, IPA works; rail
search label shortened. Not done: a mobile jump list on Account; required consents shown as text instead of locked
switches; Progress still opens with an average score; rule-based tip shown under "Coach" while the AI note streams.

**Frontend engineer.** Verdict: approve after changes; bundle split correct; no API, auth, secret or external-call
changes. Fixed: collapsed-rail links had no accessible name; no error boundary for lazy routes (added, plus one
reload on stale chunks); palette double-run and silent failures; WebGL context loss and incomplete disposal (now
returns to the poster and frees the context); per-frame work when the ribbon is hidden; adaptive-quality warm-up;
`L` playing the example during a recording; Today's Enter without repeat/IME guards; `roundRect` fallback;
`aria-expanded`, Home/End, `aria-current="location"`; WebGL probe moved off the mount path; import `.catch`; Ctrl K
over another dialog; Devanagari/kana folding. Not done: re-localising palette course titles on locale change
without reopening; repainting the waveform colours on theme change mid-recording; drawing only on new samples.

## 6. Accessibility notes

- Landmarks, skip link, one h1 per page, headings in order (Account sections are now real `<section>`s with h2).
- Palette: native modal `<dialog>`, combobox + listbox with `aria-activedescendant`; focus returns on close.
- Collapsed rail keeps visible-on-hover tooltips and screen-reader names.
- Landing: all story text is real DOM; the canvas and poster are `aria-hidden`; reduced motion shows the still
  poster; idle settling never runs after keyboard scrolling.
- Contrast over the 3D scene cannot be computed by axe; copy sits on ≥ 84%-opaque stage panels, the hero copy
  is framed away from the ribbon, and the page background is the stage colour.
- Not done: manual screen-reader pass (VoiceOver/NVDA), Windows High Contrast check.

## 7. Limitations

- Mock backend only; no production data, no real scoring latency.
- Chromium only; Firefox and WebKit e2e projects not run here.
- 3D quality and frame rate judged from software-rendered screenshots, not real GPUs or phones.
- Reference sites were studied through the device browser pane; igloo.inc never got past its loader there.
- Reddit was unreachable for competitor research (doc 02 says so).
- The first-run (new learner) Today layout can't be seen in the mock (42 attempts always), so it was reviewed from
  code and unit tests only.
- PNG app icons were not regenerated for the new mark (SVG icon updated).

## 8. Recommendations (next)

1. Make the engine's 10-minute session the single Next-up action on Today when placement is done, and turn
   "Lessons for you" into plain rows.
2. Fix the mock to support a true new learner (0 attempts) so the two pre-existing e2e failures can pass.
3. Run the Firefox/WebKit e2e projects and a real-device performance pass (mid-range Android, iPhone) including 3D
   frame time and INP from field data (web-vitals beacon, if analytics consent allows).
4. A short moderated study with 5–8 learners from the target L1 groups on: Learn grouping, the demoted score, the
   AI label, and whether anyone uses shortcuts on desktop.
5. Bring the motif into the app: processing state driven by the real scoring stage; focus-sound tiles on Today.
6. Mobile Account jump list; consents as text where they cannot be turned off.
7. Per-scene poster stills for no-WebGL and reduced-motion visitors.
