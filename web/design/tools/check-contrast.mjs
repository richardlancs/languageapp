// WCAG 2.1 contrast check for every pair in tokens.json contrast_pairs.
// A pair is [fg, bg] (needs 4.5:1), [fg, bg, min], or { fg, bg, min, use, themes } (themes defaults to both).
// min is 4.5 for body text and 3 for large text, UI component boundaries and focus rings.
// Also fails if accent / accent-strong is ever listed as a foreground: lime is a fill, never text.
// Every pair is checked twice: with the light colours, then with the dark theme's overrides (color_dark) on top.
// web/app/src/styles/contrast.test.ts re-implements the same maths; keep the two in step.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
const dir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const t = JSON.parse(fs.readFileSync(path.join(dir, "tokens.json"), "utf8"));
const lum = (hex) => {
  if (!/^#[0-9a-f]{6}$/i.test(hex)) throw new Error(`not a 6-digit hex colour: ${hex}`);
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};
const NEVER_TEXT = ["accent", "accent-strong"];
const THEMES = { light: (n) => t.color[n], dark: (n) => t.color_dark[n] ?? t.color[n] };
for (const n of Object.keys(t.color_dark)) if (!t.color[n]) { console.log(`FAIL color_dark.${n} has no light token`); process.exit(1); }
let fail = 0;
for (const [theme, get] of Object.entries(THEMES)) {
  for (const p of t.contrast_pairs) {
    const { fg, bg, min = 4.5, use = "", themes = ["light", "dark"] } = Array.isArray(p) ? { fg: p[0], bg: p[1], min: p[2] } : p;
    if (!themes.includes(theme)) continue;
    let problem = "";
    if (min !== 4.5 && min !== 3) problem = `min must be 4.5 or 3, got ${min}`;
    else if (NEVER_TEXT.includes(fg)) problem = `${fg} is a fill colour and must never be used as text`;
    else if (!t.color[fg] || !t.color[bg]) problem = "unknown token";
    if (problem) {
      fail++;
      console.log(`FAIL [${theme}] ${fg} on ${bg}: ${problem}`);
      continue;
    }
    const a = lum(get(fg).value), b = lum(get(bg).value);
    const r = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    const ok = r >= min;
    if (!ok) fail++;
    console.log(`${ok ? "PASS" : "FAIL"} [${theme}] ${r.toFixed(2)}:1 (needs ${min})  ${fg} on ${bg}${use ? `  [${use}]` : ""}`);
  }
}
const total = t.contrast_pairs.reduce((n, p) => n + (Array.isArray(p) ? 2 : (p.themes ?? ["light", "dark"]).length), 0);
console.log(`${total - fail} of ${total} checks pass (${t.contrast_pairs.length} pairs, light and dark)`);
process.exit(fail ? 1 : 0);
