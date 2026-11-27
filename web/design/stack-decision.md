# Decision: Vite SPA (React + TypeScript), not Next.js

Status: proposed in P0-UX-1, for Richard to confirm.

**Choice:** Vite + React + TypeScript single-page app with React Router. Styling uses CSS variables from `tokens.css` with CSS modules. The API client is generated from `openapi/openapi.yaml`, and the app is PWA-installable.

**Why:**
- After login, the product is fully client-side: recorder, Web Audio and the WebSocket. Server rendering adds nothing for these screens.
- The marketing site has different needs: SEO, content edits and a different release cadence. It can be a separate static site, such as Astro, so it does not have to share this codebase. That removes the main reason to pick Next.js.
- Static hosting on a CDN is cheap and simple, and it suits the "boring backend owns everything" rule. The Rust api-gateway serves no HTML.
- Development is faster with Vite, and there is no Node server to operate.

**Cost of this choice:** shared links to results pages have no server-rendered previews. If we later need them, a tiny edge function can render OG tags.

**Revisit if:** the marketing site and the app need to share pages, or SEO is needed for public lesson pages.
