// Validates content/: phonemes.json, skills.yaml, l1_profiles/*.yaml, l1_profiles/_sources.yaml.
// Run: cd content/tools && npm install && npm run validate
// Exits 1 on any error. Prints a summary that includes the number of entries with `citation: TODO`.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import YAML from "yaml";
import Ajv2020 from "ajv/dist/2020.js";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const errors = [];
const err = (f, m) => errors.push(`${f}: ${m}`);
const read = (rel) => fs.readFileSync(path.join(root, rel), "utf8");

// ---- phonemes.json -------------------------------------------------------
// The contract: exactly these 39 CMU ARPAbet symbols. Backend and ML hard-code the same set.
const EXPECTED = "AA AE AH AO AW AY B CH D DH EH ER EY F G HH IH IY JH K L M N NG OW OY P R S SH T TH UH UW V W Y Z ZH".split(" ");
const EXPECTED_VOWELS = "AA AE AH AO AW AY EH ER EY IH IY OW OY UH UW".split(" ");
const inv = JSON.parse(read("phonemes.json"));
const symbols = inv.phonemes.map((p) => p.arpabet);
const phones = new Set(symbols);
const vowels = new Set(inv.phonemes.filter((p) => p.type === "vowel").map((p) => p.arpabet));
if (symbols.length !== 39 || phones.size !== 39) err("phonemes.json", `expected 39 unique phones, found ${symbols.length} (${phones.size} unique)`);
for (const s of EXPECTED) if (!phones.has(s)) err("phonemes.json", `missing phone ${s}`);
for (const s of phones) if (!EXPECTED.includes(s)) err("phonemes.json", `unexpected phone ${s}`);
for (const s of EXPECTED_VOWELS) if (!vowels.has(s)) err("phonemes.json", `${s} must have type vowel`);
for (const s of vowels) if (!EXPECTED_VOWELS.includes(s)) err("phonemes.json", `${s} must have type consonant`);
if (inv.phone_count !== undefined && inv.phone_count !== 39) err("phonemes.json", "phone_count must be 39");

// A transcription token: vowel + stress digit, or bare consonant.
const checkToken = (f, tok) => {
  const m = /^([A-Z]{1,2})([012]?)$/.exec(tok);
  if (!m || !phones.has(m[1])) return err(f, `unknown phone token '${tok}'`);
  if (vowels.has(m[1]) && !m[2]) err(f, `vowel '${tok}' needs a stress digit`);
  if (!vowels.has(m[1]) && m[2]) err(f, `stress digit on consonant '${tok}'`);
};
for (const p of inv.phonemes) {
  for (const k of ["arpabet", "ipa_us", "type", "features", "articulation", "mouth_diagram"]) {
    if (p[k] === undefined) err("phonemes.json", `${p.arpabet ?? "?"} missing ${k}`);
  }
  for (const ex of p.example_transcriptions ?? []) {
    const toks = ex.phones.trim().split(/\s+/);
    toks.forEach((t) => checkToken(`phonemes.json ${p.arpabet} example '${ex.word}'`, t));
    if (!toks.some((t) => t.replace(/[012]$/, "") === p.arpabet)) err("phonemes.json", `${p.arpabet} example '${ex.word}' does not contain ${p.arpabet}`);
  }
}

// Bare phone symbol (profiles, skills): no stress digit allowed.
const checkPhone = (f, sym) => {
  if (!phones.has(sym)) err(f, `unknown phone '${sym}'`);
};

// ---- skills.yaml ---------------------------------------------------------
const CONTEXTS = new Set(["onset", "coda", "cluster", "unstressed"]);
const skillsDoc = YAML.parse(read("skills.yaml"));
const skills = new Map();
const skillRe = /^(phone:([A-Z]{1,2})(@([a-z_]+))?|contrast:([A-Z]{1,2})-([A-Z]{1,2})|stress:[a-z_]+|rhythm:[a-z_]+)$/;
for (const s of skillsDoc.skills) {
  const f = `skills.yaml ${s.id}`;
  if (skills.has(s.id)) err("skills.yaml", `duplicate ${s.id}`);
  skills.set(s.id, s);
  const m = skillRe.exec(s.id);
  if (!m) { err("skills.yaml", `bad id format ${s.id}`); continue; }
  for (const k of ["display_name", "phonemes", "functional_load", "prerequisites"]) if (s[k] === undefined) err(f, `missing ${k}`);
  (s.phonemes ?? []).forEach((p) => checkPhone(f, p));
  if (!(Number.isInteger(s.functional_load) && s.functional_load >= 1 && s.functional_load <= 5)) err(f, "functional_load must be an integer 1-5");
  if (m[2]) {
    checkPhone(f, m[2]);
    if (m[4] && !CONTEXTS.has(m[4])) err(f, `unknown context @${m[4]}`);
    if (JSON.stringify(s.phonemes) !== JSON.stringify([m[2]])) err(f, `phonemes must be [${m[2]}]`);
  }
  if (m[5]) {
    checkPhone(f, m[5]); checkPhone(f, m[6]);
    if (m[5] === m[6]) err(f, "contrast of a phone with itself");
    if (skills.has(`contrast:${m[6]}-${m[5]}`)) err(f, `reversed duplicate of contrast:${m[6]}-${m[5]}`);
    if (new Set(s.phonemes).size !== 2 || !s.phonemes.includes(m[5]) || !s.phonemes.includes(m[6])) err(f, `phonemes must be [${m[5]}, ${m[6]}]`);
  }
}
for (const s of skillsDoc.skills) for (const p of s.prerequisites ?? []) if (!skills.has(p)) err("skills.yaml", `${s.id} unknown prerequisite ${p}`);
for (const p of phones) if (!skills.has(`phone:${p}`)) err("skills.yaml", `missing base skill phone:${p}`);
// prerequisite cycles
const state = new Map();
const visit = (id, stack) => {
  if (state.get(id) === 2) return;
  if (state.get(id) === 1) return err("skills.yaml", `prerequisite cycle: ${[...stack, id].join(" -> ")}`);
  state.set(id, 1);
  for (const p of skills.get(id)?.prerequisites ?? []) if (skills.has(p)) visit(p, [...stack, id]);
  state.set(id, 2);
};
for (const id of skills.keys()) visit(id, []);

// ---- sources -------------------------------------------------------------
const pdir = path.join(root, "l1_profiles");
const sources = YAML.parse(read("l1_profiles/_sources.yaml"));
for (const [k, v] of Object.entries(sources)) {
  if (!/^[A-Z][A-Z0-9_]+$/.test(k) || k === "TODO") err("_sources.yaml", `bad key ${k}`);
  if (!v?.ref) err("_sources.yaml", `${k} missing ref`);
  if (!["bibliographic", "partial"].includes(v?.verified_online)) err("_sources.yaml", `${k} verified_online must be bibliographic or partial`);
  if (v?.verified_online === "partial" && !v.unverified) err("_sources.yaml", `${k} is partial but does not say what is unverified`);
}
const usedSources = new Set();

// ---- l1_profiles ---------------------------------------------------------
const LAUNCH_L1S = ["zh", "yue", "ja", "ko", "vi", "hi"];
const ajv = new Ajv2020({ allErrors: true });
const validate = ajv.compile(JSON.parse(read("schema/l1_profile.schema.json")));
const SECTIONS = ["substitutions", "deletions", "insertions", "vowel_mergers", "distortions", "prosody"];
let todo = 0, entries = 0;
const perL1 = [];
const files = fs.readdirSync(pdir).filter((f) => f.endsWith(".yaml") && !f.startsWith("_")).sort();
for (const l1 of LAUNCH_L1S) if (!files.includes(`${l1}.yaml`)) err("l1_profiles", `missing launch profile ${l1}.yaml`);
for (const file of files) {
  const f = `l1_profiles/${file}`;
  const doc = YAML.parse(fs.readFileSync(path.join(pdir, file), "utf8"));
  if (!validate(doc)) validate.errors.forEach((e) => err(f, `schema ${e.instancePath} ${e.message}`));
  if (doc.l1 !== file.replace(/\.yaml$/, "")) err(f, `l1 '${doc.l1}' does not match file name`);
  let n = 0, t = 0;
  for (const key of SECTIONS) {
    (doc[key] ?? []).forEach((e, i) => {
      const where = `${f} ${key}[${i}]`;
      n++;
      [e.target, ...(e.replacements ?? []), ...(e.pair ?? []), ...(e.inserted ?? [])].filter(Boolean).forEach((p) => checkPhone(where, p));
      if (e.replacements?.includes(e.target)) err(where, "replacement equals target");
      for (const s of [e.skill, ...(e.also_skills ?? [])].filter(Boolean)) if (!skills.has(s)) err(where, `unknown skill ${s}`);
      if (e.citation === "TODO") t++;
      else if (Array.isArray(e.citation)) {
        for (const c of e.citation) {
          const key = typeof c === "string" ? c : c?.ref;
          if (key === "TODO") err(where, "write `citation: TODO` on its own, not inside a list");
          else if (!sources[key]) err(where, `unknown citation ${key}`);
          else usedSources.add(key);
        }
      }
    });
  }
  entries += n; todo += t;
  perL1.push(`${doc.l1}: ${n} entries, ${t} TODO`);
}
for (const k of Object.keys(sources)) if (!usedSources.has(k)) err("_sources.yaml", `${k} is not cited by any profile`);

console.log(`phones=${phones.size} skills=${skills.size} sources=${Object.keys(sources).length} profiles=${files.length} profile_entries=${entries} citation_TODOs=${todo}`);
console.log(perL1.join("\n"));
if (errors.length) { console.error(`\n${errors.length} error(s):\n` + errors.join("\n")); process.exit(1); }
console.log("content OK");
