// WCAG 2.1 contrast check for every pair in tokens.json contrast_pairs. Fails below 4.5:1.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
const dir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const t = JSON.parse(fs.readFileSync(path.join(dir, "tokens.json"), "utf8"));
const lum = (hex) => {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};
let fail = 0;
for (const [fg, bg] of t.contrast_pairs) {
  const a = lum(t.color[fg].value), b = lum(t.color[bg].value);
  const r = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  const ok = r >= 4.5;
  if (!ok) fail++;
  console.log(`${ok ? "PASS" : "FAIL"} ${r.toFixed(2)}:1  ${fg} on ${bg}`);
}
process.exit(fail ? 1 : 0);
