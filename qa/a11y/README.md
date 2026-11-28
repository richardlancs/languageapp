# qa/a11y

axe-core (WCAG 2.1 A + AA tags) over every `web/app` route in mock mode and every `web/site` page, at 1280 px and 360 px, in Chrome.

```sh
(cd web/app && pnpm install)     # Prism and Vite are started from there
cd qa/a11y && pnpm install
A11Y_NO_FAIL=1 pnpm test         # record only; without it the signed-in test fails on serious/critical findings
pnpm report                      # results/*.json + open-issues.md + keyboard-notes.md -> report.md
```
Ports: app 5190, Prism 4020, site 4175 (`serve-site.mjs` builds `web/site` into a temp dir). `keyboard.spec.ts` is the keyboard probe; `probe.spec.ts` logs title and `lang` per route. Findings: `report.md`.
