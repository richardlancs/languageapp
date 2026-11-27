# web/design (P0-UX-1)

This is a draft for Richard to review. Open `index.html` in a browser; there is no build step.

- `tokens.json` is the source of truth. Regenerate the CSS with `node tools/build-tokens.mjs`.
- `node tools/check-contrast.mjs` checks every text/background pair against WCAG AA (4.5:1). All 11 pairs pass.
- Read `ia.md`, `components.md` and `stack-decision.md` (Vite SPA) alongside the wireframes.

Not covered yet: dark mode tokens, the articulation and mouth-diagram assets, Figma files, and CEO/director review.
