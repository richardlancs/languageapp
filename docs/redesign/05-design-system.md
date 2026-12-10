# 05 · Design system (v1, redesign)

Source of truth: `web/design/tokens.json` → `node web/design/tools/build-tokens.mjs` → `web/design/tokens.css`.
Checks: `node web/design/tools/check-contrast.mjs` (125/125 pairs pass, light and dark), `src/styles/contrast.test.ts`
(no hard-coded colours in CSS/TSX, semantic tokens equal the step they name), `src/styles/motion.test.ts`
(no hard-coded durations; reduced motion zeroes the motion tokens), `components/Icon.test.tsx` (no emoji or glyph icons).

## 1. Principles

1. **One brand, two densities.** The landing is a dark *stage* with one studio-lit object; the app is a quiet, dense
   workspace. They share the mark, the verdict colours, the type pair and the motion curve.
2. **Measured vs interpreted.** Anything we measured carries a mono caption ("Measured from your recording"); AI text
   carries "Coach note (AI)". Scores are plain numbers (no counting animation), never invented, never shown without data.
3. **One primary per screen.** `.btn.primary` is graphite "action" ink; secondary is bordered; repeated actions are
   `.btn.quiet`. Signal blue is for links, focus and selection, not for a second primary.
4. **Meaning never by colour alone.** Every verdict has an icon and a word.

## 2. Colour

| Role | Light | Dark | Notes |
|---|---|---|---|
| `bg` / `surface` / `surface-2` | #F4F5F7 / #FFFFFF / #ECEEF1 | #0D0F12 / #15181D / #1D2128 | Graphite neutrals with a faint cool tint |
| `border` / `hairline` | #DCDFE4 / #E4E7EB | darker steps | Hairlines separate rows inside one card |
| `text` / `text-muted` | #111418 / #4E555F | #EDF0F3 / #9AA2AE | Both ≥ 4.5:1 on every surface |
| `action` / `action-strong` / `on-action` | #111418 / #2B3038 / #FFF | #E9ECF0 / … / #111418 | The primary button |
| `primary` ("Signal") / `primary-strong` | #0A5FC4 / #084C9E | #6CB4FF | Links, focus ring, selection, the rail's current item |
| `tint` / `tint-edge` | primary-50 / primary-100 | dark steps | Selected option backgrounds |
| `accent` (lime) | #C8F169 | same | **Only** the record control ("on air"); never text |
| Verdicts `good` / `close` / `miss` / `unsure` | jade / ochre / coral-red / neutral-600 | dark equivalents | Each with an `-bg` and an icon |
| `stage`, `stage-raised`, `stage-line`, `stage-text`, `stage-muted`, `stage-signal` | #0B0D10, #14171C, #262B33, #EDF0F3, #9AA2AE, #7CC4FF | — | Landing and sign-up/log-in backdrop |

`.theme-stage` (generated) applies the full dark token set to a subtree, so the landing is dark whatever the
learner's theme and every component inside it (verdict chips, cards, buttons) stays correct.

## 3. Type

- **Be Vietnam Pro** 400/600 for UI and display (covers Vietnamese). Display: `clamp(2.5rem, 5.6vw, 4.75rem)`,
  line-height 1.02, tracking −0.035em; h2 on the landing `clamp(1.75rem, 3.2vw, 2.625rem)`. App h1 `font-size-2xl`.
- **JetBrains Mono** 400 (latin + vietnamese subsets) as the technical voice: figure captions, scene numbers,
  keyboard hints (`kbd`), counts and timers (`.mono`, `.caption`, `.tabular`).
- IPA: no web-font subset covers IPA, so IPA symbols fall back to system fonts (as before).
- CJK, Thai, Devanagari: system/Noto fallbacks (unchanged).

## 4. Space, shape, elevation

- 4/8 px grid: `space-1…8` = 4, 8, 12, 16, 24, 32, 48, 64.
- Radii: `sm` 6, `control` 8 (buttons, inputs), `md` 10 (chips, tiles), `lg` 14 (cards, panels).
- Elevation: `shadow-card` is a hairline ring (no drop shadow) in the app; `shadow-overlay` for the palette and sheets.
- Sizes: `page-max` 1200, `reading-max` 680, `rail` 64 / `rail-open` 216, `tap-min` 44.

## 5. Motion

- Tokens: `fast` 120 ms (feedback), `base` 200 ms (panels), `scene` 320 ms (page and stage changes);
  ease `cubic-bezier(0.2, 0.8, 0.2, 1)`.
- `prefers-reduced-motion`: all motion tokens become 0 ms; the landing shows the still poster instead of the
  scroll-driven 3D camera; Today's streak celebration and results reveals show their final state.
- No bouncing, no staggered reveals inside task screens.

## 6. Focus and keyboard

- 2 px Signal focus ring with offset on every interactive element; no ring on programmatic focus of headings/main.
- `kbd` hints (mono, hairline box) are `aria-hidden` and hidden on coarse pointers and below 600 px.
- Global: ⌘K/Ctrl K or `/` command palette; `G` then `T/L/S/P` for the four destinations; `?` shortcut sheet.
  Drill: `Space` record/stop, `L` listen (never while recording). Results: `R` try again, `Enter` next,
  `1` example, `2` your recording.

## 7. Components (new or reworked)

| Component | File | Notes |
|---|---|---|
| Mark | `components/Mark.tsx` | Four bars (`MARK_SHAPE` 0.42/0.78/1/0.6), third bar Signal; optional live `levels` |
| AppShell | `shell/AppShell.tsx` | Rail (collapsible 64/216, remembered), phone top bar + bottom nav, focus mode, error boundary + Suspense around pages |
| CommandPalette | `shell/CommandPalette.tsx`, `palette.ts` | Native `<dialog>`, ARIA combobox/listbox, grouped results, IPA keywords |
| ShortcutSheet | `shell/shortcuts.tsx` | `?` |
| SectionTabs | `components/SectionTabs.tsx` | Learn (Courses/Practice) and Progress (Your sounds/Weekly reports) |
| Waveform | `recorder/Waveform.tsx` | Rolling bars from the real analyser (one per 50 ms), voiced vs quiet frames; flat dotted baseline when idle |
| Results layout | `results/ResultsView.tsx` | Verdict + counts → actions → measured sounds and A/B compare → coach note (AI) → details |
| LandingStage | `landing/stage/LandingStage.tsx` | Poster first, three.js scene lazily after idle when WebGL2 is available |
| RouteErrorBoundary | `components/RouteErrorBoundary.tsx` | Reload offer when a page chunk fails; one automatic reload on stale chunks |

## 8. The motif

The four-bar mark is the product's output (a word quantised into its sounds). It appears as the logo, the landing's
final scene, the poster, the sign-up backdrop and the Today hero ornament. Recommended next uses (not built): loading
and processing states driven by the real scoring stage, and the verdict tile row on Today's focus sounds.
