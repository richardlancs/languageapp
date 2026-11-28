# web/site: Clearspeak marketing site

Static HTML/CSS plus one small ES module for live prices. No framework and no npm dependencies.

```sh
node build.mjs          # or: npm run build   -> dist/
node --test test/       # or: npm test
```

## Config (env, read at build time)

| Variable | Default | Used for |
| --- | --- | --- |
| `SITE_API_BASE` | `http://localhost:8080` | `<meta name="cs-api-base">`; the pricing page fetches `GET {API_BASE}/v1/plans?region=XX` and the CSP `connect-src` |
| `SITE_APP_URL` | `http://localhost:5173` | `<meta name="cs-app-url">`; CTAs to `{APP_URL}/signup` and `{APP_URL}/pricing` |
| `SITE_ORIGIN` | `http://localhost:4174` | absolute URLs in `hreflang` / `canonical` links |

## Layout

- `/` is English; other locales are at `/<tag>/` (`zh-Hans`, `zh-Hant`, `ja`, `ko`, `vi`, `hi`). Pages: home, `pricing/`, `privacy/`, `404.html` per locale. The host should serve `/404.html` (or `/<tag>/404.html`) for unknown paths.
- `i18n/<tag>.json`: flat keys, `{placeholder}` interpolation. `en` is the source. Non-English files are machine drafts (`_meta.status` / `review_status` = `machine_draft`) awaiting native review. The build fails on a missing or unknown key, or on placeholders that differ from `en`.
- `../design/tokens.css` is copied into `dist/assets/` unchanged; `src/site.css` only uses its variables. `src/assets/hero.svg` refers to tokens as `%%--token%%`, filled in at build.
- `src/plans.js` (price formatting with `Intl.NumberFormat`, zero-decimal currencies such as JPY, entitlement lines, `null` = unlimited) is shared by the build and the browser.
- Pricing: the build renders a sample table from `fixtures/plans.json` (copied from the OpenAPI `GET /v1/plans` example). `src/site.js` then requests live prices; the region comes from `?region=XX`, then the browser locale, then the page locale. If the request fails the sample table stays and the status line says so. All prices are placeholders and are labelled as such.
- Fonts: system/local only, per-locale stacks via `:lang()`; CJK line height token, `line-break: strict` for zh/ja, `word-break: keep-all` for ko, taller line height for hi.
