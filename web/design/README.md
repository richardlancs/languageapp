# web/design (P0-UX-1)

This is a draft for Richard to review. Open `index.html` in a browser; there is no build step.

- `tokens.json` is the source of truth. Regenerate the CSS with `node tools/build-tokens.mjs`. The groups `color_dark`, `shadow_dark` and `effect_dark` hold the dark theme (overrides only; a token missing there keeps its light value).
- `node tools/check-contrast.mjs` checks every pair in `contrast_pairs` against WCAG 2.1 AA, once with the light colours and once with the dark overrides (a pair may set `themes: ["dark"]`): 4.5:1 for body text, 3:1 for large text, control edges and focus rings (a pair is `[fg, bg]`, `[fg, bg, min]` or `{ fg, bg, min, use }`). It also fails if lime `accent` is ever listed as text. `web/app/src/styles/contrast.test.ts` runs the same check in the app's unit tests.

## Palette

Tonal scales 50 to 900 (`--color-primary-*`, `--color-secondary-*`, `--color-accent-*`, `--color-neutral-*`; OKLCH in each token's `note`) and semantic tokens that point at one step each (the note says which, and a unit test checks the values match). Components use the semantic tokens only.

| Role | Token | Value |
|---|---|---|
| Page, card, sunken | `bg`, `surface`, `surface-2` | neutral-50 #F6F7FB, #FFFFFF, neutral-100 #EEF0F5 |
| Text | `text`, `text-muted` | neutral-900 #12142B (ink), neutral-600 #4A5068 |
| Primary: Ultramarine | `primary`, `primary-strong`, `on-primary`, `focus` | primary-600 #2F3BD6, primary-700 #232CAE, #FFFFFF, primary-600 |
| Secondary: Jade | `secondary`, `secondary-strong`, `on-secondary`, `success` | secondary-600 #047C54, secondary-700 #016141, #FFFFFF, secondary-600 |
| Accent: Electric lime | `accent`, `accent-strong`, `on-accent` | accent-300 #C8F169, accent-400 #A9D93F, ink |
| Verdicts | `verdict-good/close/miss/unsure` (+ `-bg`) | #016141 on #D0F4E0, ochre #775801 on #FEF1BF, #B42318 on #FEEBEA, #4A5068 on #EEF0F5 |

Lime is a fill only: ink on it, an ink ring around the record button, never text.

## Dark theme

The app has a dark theme. The learner picks System (default), Light or Dark on the Account page (`web/app/src/theme/`).

- **How it switches.** System follows `prefers-color-scheme`. A saved Light or Dark sets `data-theme` on `<html>`. `tokens.css` has the light values on `:root`, the dark overrides under `@media (prefers-color-scheme: dark) { :root:not([data-theme="light"]) }` and under `:root[data-theme="dark"]`, and sets `color-scheme` in each so native controls, scrollbars and the time input match. A small inline script in `web/app/index.html` applies the saved choice before first paint (no flash) and sets the browser `theme-color`.
- **Palette.** Same Clear-signal brand on deep ink: page `bg` #0E1022, cards `surface` #181B35 (elevation is lighter, not a heavier shadow), `surface-2` #242949, text #ECEEF8 and #A7ADC7. Ultramarine lifts to #93ADFF (buttons take ink text, `on-primary` #0E1022), Jade to #46B686. Lime and its ink stay as they are, so the record button is the same lime disc; its ring and the "recording" fill follow `text`, so they turn light.
- **Verdicts** stay four different states without hue: each is a light word on a dark tint plus its icon and label (clear #6FD9A3, close #F0C24A, different #FF938A, unsure #B4BAD2).
- **Components use semantic tokens only.** New ones replace direct scale steps: `tint` and `tint-edge` (were primary-50/100), `lime-tint` and `lime-tint-strong` (accent-100/200), `outline` (neutral-400), `off-track` (neutral-300), `scrim`, `secondary-light`. A unit test fails on a hard-coded colour or a palette step in any stylesheet or component. Exceptions: the landing phone mock-up and hero photo scene are physical objects and keep fixed ink and white.
- **Photographs.** `effect-photo-dim`, `effect-object-dim` and `effect-image-dim` are CSS filters: the landing room is dimmed to evening, the wooden stand less so, and prompt pictures from the server a little, with a hairline edge.
- **Contrast.** Every pair passes in both themes (`node tools/check-contrast.mjs`: 113 of 113 checks, 58 pairs). The `outline` pairs (3:1 on every surface) are checked in dark only; the light edge is decorative as before.

Files that cannot read CSS variables carry the hex values by hand, with a note: `web/app/index.html` (theme-color in both themes, the first-paint page colour, and the theme script), `web/app/public/manifest.webmanifest` (theme #2F3BD6, background #F6F7FB; JSON has no comments), `web/app/public/icon.svg` (and `scripts/gen-icons.mjs`, which renders the PNGs from it), `mobile/capacitor.config.ts`. Change them together with `tokens.json`.
- Read `ia.md`, `components.md` and `stack-decision.md` (Vite SPA) alongside the wireframes.

Not covered yet: the articulation and mouth-diagram assets, Figma files, and CEO/director review.
