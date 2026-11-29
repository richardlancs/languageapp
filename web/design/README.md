# web/design (P0-UX-1)

This is a draft for Richard to review. Open `index.html` in a browser; there is no build step.

- `tokens.json` is the source of truth. Regenerate the CSS with `node tools/build-tokens.mjs`.
- `node tools/check-contrast.mjs` checks every pair in `contrast_pairs` against WCAG 2.1 AA: 4.5:1 for body text, 3:1 for large text, control edges and focus rings (a pair is `[fg, bg]`, `[fg, bg, min]` or `{ fg, bg, min, use }`). It also fails if lime `accent` is ever listed as text. `web/app/src/styles/contrast.test.ts` runs the same check in the app's unit tests.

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

Lime is a fill only: ink on it, an ink ring around the record button, never text. There is no dark mode; the app ships light only and none is planned in this palette.

Files that cannot read CSS variables carry the hex values by hand, with a note: `web/app/index.html` (theme-color), `web/app/public/manifest.webmanifest` (theme #2F3BD6, background #F6F7FB; JSON has no comments), `web/app/public/icon.svg` (and `scripts/gen-icons.mjs`, which renders the PNGs from it), `mobile/capacitor.config.ts`. Change them together with `tokens.json`.
- Read `ia.md`, `components.md` and `stack-decision.md` (Vite SPA) alongside the wireframes.

Not covered yet: dark mode (deliberately none), the articulation and mouth-diagram assets, Figma files, and CEO/director review.
