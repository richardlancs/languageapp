// Validates content/: phonemes.json, skills.yaml, l1_profiles/*.yaml.
// Run: cd content/tools && npm install && npm run validate
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import YAML from "yaml";
import Ajv2020 from "ajv/dist/2020.js";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const errors = [];
const err = (f, m) => errors.push(`${f}: ${m}`);

const inv = JSON.parse(fs.readFileSync(path.join(root, "phonemes.json"), "utf8"));
const phones = new Set(inv.phonemes.map((p) => p.arpabet));
const vowels = new Set(inv.phonemes.filter((p) => p.type === "vowel").map((p) => p.arpabet));
if (phones.size !== 39) err("phonemes.json", `expected 39 phones, found ${phones.size}`);

const checkPhone = (f, sym) => {
  const m = /^([A-Z]{1,2})([012]?)$/.exec(sym);
  if (!m || !phones.has(m[1])) return err(f, `unknown phone '${sym}'`);
  if (m[2] && !vowels.has(m[1])) err(f, `stress digit on consonant '${sym}'`);
};

const skillsDoc = YAML.parse(fs.readFileSync(path.join(root, "skills.yaml"), "utf8"));
const skills = new Set();
const skillRe = /^(phone:[A-Z]{1,2}(@[a-z_]+)?|contrast:[A-Z]{1,2}-[A-Z]{1,2}|stress:[a-z_]+|rhythm:[a-z_]+)$/;
for (const s of skillsDoc.skills) {
  if (skills.has(s.id)) err("skills.yaml", `duplicate ${s.id}`);
  skills.add(s.id);
  if (!skillRe.test(s.id)) err("skills.yaml", `bad id format ${s.id}`);
  s.phonemes.forEach((p) => checkPhone(`skills.yaml ${s.id}`, p));
  if (!(s.functional_load >= 1 && s.functional_load <= 5)) err("skills.yaml", `${s.id} functional_load out of range`);
}
for (const s of skillsDoc.skills) for (const p of s.prerequisites) if (!skills.has(p)) err("skills.yaml", `${s.id} unknown prerequisite ${p}`);

const ajv = new Ajv2020({ allErrors: true });
const validate = ajv.compile(JSON.parse(fs.readFileSync(path.join(root, "schema/l1_profile.schema.json"), "utf8")));
const pdir = path.join(root, "l1_profiles");
const sources = YAML.parse(fs.readFileSync(path.join(pdir, "_sources.yaml"), "utf8"));
let todo = 0, entries = 0;
for (const file of fs.readdirSync(pdir).filter((f) => f.endsWith(".yaml") && !f.startsWith("_"))) {
  const f = `l1_profiles/${file}`;
  const doc = YAML.parse(fs.readFileSync(path.join(pdir, file), "utf8"));
  if (!validate(doc)) validate.errors.forEach((e) => err(f, `${e.instancePath} ${e.message}`));
  for (const key of ["substitutions", "deletions", "insertions", "vowel_mergers", "distortions", "prosody"]) {
    for (const e of doc[key] ?? []) {
      entries++;
      [e.target, e.inserted, ...(e.replacements ?? []), ...(e.pair ?? [])].filter(Boolean).forEach((p) => checkPhone(f, p));
      if (e.skill && !skills.has(e.skill)) err(f, `unknown skill ${e.skill}`);
      for (const c of e.citation ?? []) {
        if (c === "TODO") todo++;
        else if (!sources[c]) err(f, `unknown citation ${c}`);
      }
    }
  }
}
console.log(`phones=${phones.size} skills=${skills.size} profile_entries=${entries} citation_TODOs=${todo}`);
if (errors.length) { console.error(errors.join("\n")); process.exit(1); }
console.log("content OK");
