# 04 · Product strategy and creative direction

Inputs: `00-audit.md`, `02-competitor-research.md`, `03-reference-sites.md`, Nielsen's ten heuristics.

## 1. The job, in one line

"Show me which sounds of my English people mishear, why, and give me the shortest practice that fixes them." Everything that does not serve that line is secondary.

Most frequent task: **start the next useful practice and record** (daily, 1 to 20 times a session).
Most valuable moment: **the result** (which sound, what we heard, what to do next, try again).

## 2. Information architecture

Before: Today · Courses · Practice · Speak · Progress (+ Account in the corner, Reports hidden in Account).
After: four destinations, grouped by intent, all existing routes kept.

```
Today        /today                 one "Next up" + your focus sounds + recent takes
Learn        /courses  /practice    one section, two tabs: Courses · Drills (same library)
Speak        /speak                 free speech + conversations (a different mode: your own words)
Progress     /progress /reports     two tabs: Sounds · Weekly reports
Account      /account (+billing, privacy)   reached from the rail footer / avatar
```

- **Command palette (⌘K / Ctrl K, and "/")**: jump to any page, course, drill, scenario or setting; actions such as "Start today's session", "Switch theme", "Change feedback strictness". Built on the ARIA combobox pattern with a native `<dialog>`.
- **Shortcuts**: `G T/L/S/P` go to sections, `?` lists shortcuts. In a drill: `Space` record/stop, `L` listen, `R` try again, `Enter` next, `Esc` leave. Shown in tooltips and the shortcut sheet; never required.
- **Desktop**: compact rail (64 px, expands to 216 px with labels; state remembered). Pages use a 12-column grid up to 1280 px instead of a 640 px column, with a contextual right panel where it helps (results details, course outline).
- **Mobile**: bottom bar with the same four destinations; Account from the top-right avatar; focus screens (drill, session, conversation) hide all chrome and keep the record control in the thumb zone.

## 3. Key journeys (target step counts)

| Journey | Before | After |
|---|---|---|
| First visit → first scored word | Landing → sign up (2 fields) → language → goal/accent → consent → mic check → Today → find a lesson → record: ~9 screens | Unchanged legally required steps (account, language, consent+age, mic). Today then opens with a single "Take the 3-minute check" or "Start lesson 1" Next-up block: one obvious action. |
| Returning: start recommended practice | 1 click on a link at the bottom of column 2, below 6 competing start buttons | 1 click (or `Enter` on Today) on the only primary button, at the top |
| Practice a specific sound | Practice → filter → find item → record (no search) | ⌘K → type "th" → Enter, or Today → focus sound → Practice |
| Compare my take with the example | 2 clicks in a wrapped row of 4 buttons | One A/B segmented player; `1`/`2` keys; slow toggle |
| Find a weekly report | Account → scroll → Reports | Progress → Weekly reports tab (or ⌘K "report") |
| Change strictness | Account → scroll ~900 px | Account → Feedback section in a sectioned settings page (side index), or from the results panel, or ⌘K |

## 4. Result screen hierarchy (the core moment)

1. **What happened** — one sentence verdict ("3 of 4 sounds clear. TH came out as S.") and the word with each sound marked (icon + word + colour).
2. **Why it matters** — the one sound to fix, with "what we heard / what we expected", and the L1-specific tip.
3. **What next** — Try again (`R`) and Next (`Enter`), always in the same place.
4. **Supporting detail on demand** — A/B playback, all sounds, stress and pitch, coach note, strictness. The 0–100 overall score stays (it is real backend data) but moves to the detail panel with its explanation, so it no longer competes with the verdicts.

Measured data (verdicts, durations, pitch) and AI-written text (coach note) are labelled differently: the coach block carries a "Written by the coach (AI)" label.

## 5. Success criteria

| Criterion | Measure | Target |
|---|---|---|
| Recommended practice is obvious | Primary buttons on Today | Exactly 1 (was 7 start-style buttons) |
| Start practice | Clicks from Today | 1, or `Enter` |
| Reach any sound/item | Keystrokes with the palette | ≤ 4 |
| Results readability | Elements above the fold at 390 px before the first action | Verdict, word, top fix, actions |
| Keyboard | Core loop done without a mouse | Yes, verified by a Playwright test |
| Consistency | Page header, tabs, buttons from shared components | All app routes |
| Accessibility | axe (WCAG 2.2 AA tags) on all routes | 0 violations; manual keyboard and screen-reader pass |
| Responsive | No horizontal overflow at 320–1920 | 0 routes |
| App performance | JS on `/login` and `/today` | Smaller than before (route splitting) |
| Landing performance | LCP lab mobile | ≤ 2.5 s with the 3D scene lazy |
| No regression | Unit, lint, typecheck, mock e2e | Green |

Assumptions that need real users: that grouping Courses and Drills into "Learn" is understood; that demoting the numeric score raises trust rather than hiding something users want; that keyboard shortcuts are used by this audience (mostly mobile in Asia, per the strategy doc).

## 6. Creative directions explored

### A · "Lattice" — acoustic crystal
A suspended lattice of instanced nodes begins as turbulent scatter and settles into a geodesic crystal as you scroll. Cool graphite, frosted glass, rim light. Strong and abstract, but the relationship to *pronunciation* is generic (it could be any AI product).

### B · "Phoneme sculpture" — from sound to structure (recommended)
The landing's object is a word. A spoken word ("think") is a ribbon of sound: its loudness envelope extruded into a flowing satin ribbon, with breath particles around it. As you scroll the camera follows it through a ring of listening planes, and the ribbon **resolves into four solid blocks, one per sound** (/θ/ /ɪ/ /ŋ/ /k/), like typeset glass and ceramic. One block shows the classic error ("said /s/") in ochre and then turns jade. The final scene stacks the blocks into the ClearSpeak mark: a quantised waveform of four bars.
It is literally what the product does (segment speech into sounds and judge each one), so every object earns its place. The same mark, bar motif and verdict colours carry into the app (recorder level meter, processing state, sound tiles), which binds the two environments.

### C · "Prism" — light lab
High-key white studio. A glass prism splits a beam of sound into a spectrum of phonemes. Elegant and calm, closest to the current brand, but the prism/spectrum metaphor is a well-worn tech cliché and a light 3D scene is harder to light convincingly.

**Selected: B**, because it is the most specific to ClearSpeak, it turns the product's real output into the art, and its motif scales down cleanly to functional UI. Risks: the ribbon must be data-shaped (we use a synthetic envelope, labelled "illustrative" in the caption, not a real user's recording); and four blocks must look crafted, so materials and lighting get most of the 3D effort.

## 7. Visual system (summary; tokens in `web/design/tokens.json`)

- **Two densities, one identity.** Landing: deep graphite stage (#0D0F12 → #15181D), studio-lit objects, real DOM type. App: neutral layered surfaces (light by default, dark theme kept), dense and quiet.
- **Colour.** Neutrals with a faint cool tint. One brand accent, "Signal" (a clear cobalt-cyan family) for interactive elements and focus. Verdicts keep their meaning and become calmer: Clear = jade, Close = ochre, Different = coral-red, always with an icon and a word. The lime "on air" record light stays, as the only bright colour, only on the record control.
- **Type.** Be Vietnam Pro (already shipped; covers Vietnamese) for UI and display, with a tighter display scale; JetBrains Mono (OFL, Vietnamese subset) as the technical voice: figure captions, timecodes, keyboard hints, counts. IPA falls back to system fonts with IPA coverage as today (no web font subset includes IPA).
- **Shape.** 8 px base grid; radii 6 / 10 / 14; buttons are rectangles with 8 px radius, not giant pills; hairline separators instead of card shadows inside the app; cards only where they group a real object (a course, a take).
- **Motif.** The four-bar quantised wave: logo, loading and processing state (bars driven by real stage, not fake progress), live level meter (driven by the analyser), empty states.
- **Motion.** 120 ms for feedback, 200 ms for panels, 320 ms for page/scene changes; one easing family (`cubic-bezier(.2,.8,.2,1)` out, `(.4,0,.2,1)` in-out). No bouncing; no staggered reveals in task screens. Reduced motion removes movement, keeps opacity.
