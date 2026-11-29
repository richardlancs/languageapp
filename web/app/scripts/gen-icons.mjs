// Renders public/icon.svg (the primary token, white bars on Ultramarine; the fill is read from icon.svg) to the PNG sizes the install
// prompt needs. Run: node scripts/gen-icons.mjs  (uses Playwright's chromium/Chrome).
import { chromium } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../public/', import.meta.url));
const svg = readFileSync(root + 'icon.svg', 'utf8');
const bars = svg.match(/<path[^>]*\/>/)[0];
const fill = svg.match(/<rect[^>]*fill="(#[0-9A-Fa-f]{6})"/)[1];
const full = (s, pad, rx) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 64 64"><rect width="64" height="64" rx="${rx}" fill="${fill}"/><g transform="translate(32 32) scale(${pad}) translate(-32 -32)">${bars}</g></svg>`;
const browser = await chromium.launch({ channel: 'chrome' }).catch(() => chromium.launch());
for (const [name, s, pad, rx] of [['icon-192.png', 192, 1, 14], ['icon-512.png', 512, 1, 14], ['icon-maskable-512.png', 512, 0.7, 0]]) {
  const page = await browser.newPage({ viewport: { width: s, height: s } });
  await page.setContent(`<body style="margin:0;background:transparent">${full(s, pad, rx)}</body>`);
  await page.screenshot({ path: root + name, omitBackground: true });
}
await browser.close();
