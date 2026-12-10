# 06 · Architecture summary (frontend redesign)

Scope: `web/app` (React 19, Vite 8, TypeScript, react-router 8, CSS modules) and `web/design` (tokens).
**Unchanged:** the Rust backend, the OpenAPI contract, authentication, the database, `web/site`, the API
client and every request the app makes. The command palette reuses existing endpoints (`GET /v1/courses`,
`GET /v1/items?limit=100`) that other screens already call. No new third-party services, no analytics, no
network calls to new hosts. Recordings are handled exactly as before.

## Routes and loading

- Every route page is `React.lazy` with route-level splitting (`src/App.tsx`). Entry chunk: **459 kB
  (144 kB gzip)**, down from one 648 kB (197 kB gzip) bundle.
- three.js (563 kB, 140 kB gzip) is only in `soundSculpture-*.js`, imported by `LandingStage` after first paint
  and an idle callback, and only when WebGL2 exists, Save-Data is off and reduced motion is not requested.
  `index.html` does not preload it.
- `AppShell` wraps each page in `RouteErrorBoundary`, so a failed chunk shows a reload offer instead of a blank
  app; `vite:preloadError` reloads once. A per-page `Suspense` inside the shell was tried and removed: React holds
  a newly shown fallback for ~300 ms, which made opening a drill take ~800 ms instead of ~90 ms in the mock e2e
  timing test. Instead, once signed in, the app prefetches the Drill, Results and Session chunks at idle.

## Shell and navigation

```
AppShell (nav | focus | bare)
├─ Desktop: rail (64/216, localStorage "clearspeak.rail") — brand, search, Today · Learn · Speak · Progress, language, shortcuts, account
├─ Phone: top bar (brand, language, search, account) + bottom nav (4 items)
├─ main#main  →  RouteErrorBoundary → Suspense → <Outlet/>
├─ CommandPalette (<dialog>, ⌘K / Ctrl K / "/")
└─ ShortcutSheet (?), useGlobalShortcuts (G then key)
```

IA: Today `/today`; Learn = `/courses` + `/practice` (tabs); Speak `/speak`; Progress = `/progress` +
`/reports` (tabs); Account `/account` (sections with anchors `#profile #language #theme #feedback #reminders
#choices #more`). All old URLs still work.

## Landing

- `Landing.tsx`: six `<section data-scene>` (speak, listen, see, tip, practice, start) with real DOM text and
  i18n in 7 locales; right-edge scene index (`aria-current="location"`); optional idle settling (only after
  wheel/touch scrolling, only within 8% of a boundary, cancelled by any key or pointer input, off under
  reduced motion).
- `stage/LandingStage.tsx`: fixed backdrop; SVG poster always rendered; maps scroll to a story position
  (section index + progress at a reading line 40% down the viewport).
- `stage/soundSculpture.ts`: vanilla three.js. Ribbon (CPU-deformed plane from an illustrative envelope,
  labelled as an illustration on the page), listening ring, four `RoundedBoxGeometry` blocks with
  `MeshPhysicalMaterial`, sprite labels, particle points shader, RoomEnvironment PMREM lighting, ACES tone mapping.
  Pauses when the tab is hidden; adaptive DPR and particle count after a warm-up; context loss returns to the
  poster; `dispose()` frees geometry, materials, textures, the PMREM environment and the GL context.

## Core loop changes

- `practice/Drill.tsx`: large prompt, `L` to listen (ignored while recording), no dead buttons without a reference.
- `recorder/Waveform.tsx`: real analyser RMS, 20 samples/s, canvas bars; `roundRect` fallback.
- `results/ResultsView.tsx`: headline from counts and score, compact plain score, actions, measured sounds with
  A/B compare, coach note (AI) after the measurement, details with a link to strictness. Keyboard `R/Enter/1/2`.

## Tests added or changed

- Unit: `shell/palette.test.ts` (ranking, grouping, folding, IPA keywords), results order test updated,
  results tests render inside a router.
- e2e (mock): helpers follow Learn → tabs; manifest theme colour; visible locale switcher; button labels read
  without `<kbd>`; new tests for palette Enter on Today and `G P` / `?` shortcuts.
- `playwright.config.ts`: `PW_CHROMIUM_PATH` lets the Chrome projects run on a Chromium binary (CI/cloud boxes).
