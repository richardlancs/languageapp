// Generates ../tokens.css from ../tokens.json. Run: node web/design/tools/build-tokens.mjs
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
const dir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const t = JSON.parse(fs.readFileSync(path.join(dir, "tokens.json"), "utf8"));
const lines = ["/* Generated from tokens.json by tools/build-tokens.mjs. Do not edit by hand. */", ":root {"];
for (const [group, entries] of Object.entries(t)) {
  if (group.startsWith("$") || group === "contrast_pairs") continue;
  for (const [k, v] of Object.entries(entries)) if (v && typeof v === "object" && "value" in v) lines.push(`  --${group}-${k}: ${v.value};`);
}
lines.push(
  "}",
  "@media (prefers-reduced-motion: reduce) { :root { --motion-press: 0ms; --motion-fast: 0ms; --motion-base: 0ms; --motion-enter: 0ms; --motion-celebrate: 0ms; --motion-stagger: 0ms; --motion-press-scale: 1; --motion-meter: 0ms; --motion-loop: 0ms; --motion-stage: 0ms; } }",
);
fs.writeFileSync(path.join(dir, "tokens.css"), lines.join("\n") + "\n");
console.log("wrote tokens.css");
