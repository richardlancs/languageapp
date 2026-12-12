// Generates ../tokens.css from ../tokens.json. Run: node web/design/tools/build-tokens.mjs
// Light values go on :root. Every `*_dark` group (color_dark, shadow_dark, effect_dark) is the dark theme: they are
// emitted twice, under prefers-color-scheme: dark (unless the learner chose Light) and under
// [data-theme="dark"] (the learner chose Dark). Tokens missing from a dark group keep their light value.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
const dir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const t = JSON.parse(fs.readFileSync(path.join(dir, "tokens.json"), "utf8"));
const isDark = (g) => g.endsWith("_dark");
const SKIP = new Set(["contrast_pairs"]);
const decl = (group, entries, pad) => Object.entries(entries).filter(([, v]) => v && typeof v === "object" && "value" in v).map(([k, v]) => `${pad}--${group}-${k}: ${v.value};`);
const lines = ["/* Generated from tokens.json by tools/build-tokens.mjs. Do not edit by hand. */", ":root {", "  color-scheme: light;"];
for (const [group, entries] of Object.entries(t)) {
  if (group.startsWith("$") || SKIP.has(group) || isDark(group)) continue;
  lines.push(...decl(group, entries, "  "));
}
lines.push("}");
const dark = (pad) => [...Object.entries(t).filter(([g]) => isDark(g)).flatMap(([g, e]) => decl(g.slice(0, -5), e, pad)), `${pad}color-scheme: dark;`];
lines.push("@media (prefers-color-scheme: dark) {", '  :root:not([data-theme="light"]) {', ...dark("    "), "  }", "}");
lines.push(':root[data-theme="dark"] {', ...dark("  "), "}");
// The landing page's stage is always dark, whatever the learner's theme: same dark tokens, scoped.
lines.push('.theme-stage {', ...dark("  "), "}");
lines.push(':root[data-theme="light"] {', "  color-scheme: light;", "}");
lines.push(
  "@media (prefers-reduced-motion: reduce) { :root { --motion-press: 0ms; --motion-fast: 0ms; --motion-base: 0ms; --motion-enter: 0ms; --motion-celebrate: 0ms; --motion-stagger: 0ms; --motion-press-scale: 1; --motion-meter: 0ms; --motion-loop: 0ms; --motion-stage: 0ms; --motion-scene: 0ms; } }",
);
fs.writeFileSync(path.join(dir, "tokens.css"), lines.join("\n") + "\n");
console.log("wrote tokens.css");
