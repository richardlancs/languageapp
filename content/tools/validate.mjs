// Validates content/: phonemes.json, skills.yaml, l1_profiles/*.yaml, l1_profiles/_sources.yaml.
// Run: cd content/tools && npm install && npm run validate
// Exits 1 on any error. Prints a summary that includes the number of entries with `citation: TODO`.
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import YAML from "yaml";
import Ajv2020 from "ajv/dist/2020.js";

const HEALTH_OK = new Set(["blood", "sick"]);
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
// Phones that a high/medium profile entry flags for an L1 (used by the coverage matrix).
const flagged = Object.fromEntries(LAUNCH_L1S.map((l) => [l, new Set()]));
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
      if (key !== "prosody" && (e.likelihood === "high" || e.likelihood === "medium")) [e.target, ...(e.pair ?? [])].filter(Boolean).forEach((p) => flagged[doc.l1]?.add(p));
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


// ---- seed bank (content/bank) -------------------------------------------
// Counts, schema, phone inventory, skills, lexicon coverage, unique and stable IDs, reference-audio entries.
// Optional: --audio-manifest <path> (default ../../ml/tts/out/manifest.json if present) checks the generated audio;
//           --require-audio makes a missing manifest an error.
{
  const args = process.argv.slice(2);
  const argVal = (k) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : undefined; };
  const bdir = path.join(root, "bank");
  const KINDS = { minimal_pair: "minimal_pairs.jsonl", word: "words.jsonl", sentence: "sentences.jsonl", phrase: "phrases.jsonl", perception: "perception.jsonl" };
  const MIN_ITEMS = 3000, MIN_CELL = 20;
  const L1_SET = new Set(LAUNCH_L1S);
  const LEVELS = new Set(["A1", "A2", "B1", "B2", "C1", "C2"]);
  const NS = "bank.content.clearspeak.invalid";
  const uuid5 = (ns, name) => {
    const nsBytes = Buffer.from(ns.replace(/-/g, ""), "hex");
    const h = crypto.createHash("sha1").update(Buffer.concat([nsBytes, Buffer.from(name, "utf8")])).digest();
    h[6] = (h[6] & 0x0f) | 0x50; h[8] = (h[8] & 0x3f) | 0x80;
    const x = h.subarray(0, 16).toString("hex");
    return `${x.slice(0, 8)}-${x.slice(8, 12)}-${x.slice(12, 16)}-${x.slice(16, 20)}-${x.slice(20)}`;
  };
  const NS_UUID = uuid5("6ba7b810-9dad-11d1-80b4-00c04fd430c8", NS); // uuid5(DNS, NS)
  const bankSchema = ajv.compile(JSON.parse(read("bank/schema/item.schema.json")));
  const lexicon = JSON.parse(read("bank/lexicon_subset.json"));
  const block = new Set(fs.readFileSync(path.join(root, "tools/bank_src/blocklist.txt"), "utf8").split(/\s+/).filter(Boolean));
  for (const [w, e] of Object.entries(lexicon)) {
    for (const k of ["us", "uk"]) e[k].split(" ").forEach((t) => checkToken(`lexicon_subset ${w} ${k}`, t));
  }
  const toks = (s) => s.trim().split(/\s+/);
  const baseOf = (t) => t.replace(/[012]$/, "");
  const isV = (t) => vowels.has(baseOf(t));
  const items = [];
  const counts = {};
  for (const [kind, file] of Object.entries(KINDS)) {
    const lines = fs.readFileSync(path.join(bdir, file), "utf8").split("\n").filter(Boolean);
    counts[kind] = lines.length;
    lines.forEach((l, n) => {
      let it;
      try { it = JSON.parse(l); } catch (e) { return err(`bank/${file}:${n + 1}`, `bad JSON ${e.message}`); }
      it.__file = `bank/${file}:${n + 1}`;
      items.push(it);
    });
  }
  const ids = new Set(), cids = new Set();
  const allSkillUse = new Map();
  for (const it of items) {
    const f = `${it.__file} ${it.content_id}`;
    const { __file, ...clean } = it;
    if (!bankSchema(clean)) { bankSchema.errors.forEach((e) => err(f, `schema ${e.instancePath} ${e.message}`)); continue; }
    if (cids.has(it.content_id)) err(f, "duplicate content_id");
    if (ids.has(it.id)) err(f, "duplicate id");
    cids.add(it.content_id); ids.add(it.id);
    if (it.id !== uuid5(NS_UUID, it.content_id)) err(f, "id is not uuid5(NS, content_id)");
    if (!LEVELS.has(it.level)) err(f, "bad level");
    for (const l of it.l1_tags) if (!L1_SET.has(l)) err(f, `bad l1 tag ${l}`);
    if (!it.skills.includes(it.primary_skill)) err(f, "primary_skill not in skills");
    for (const s of it.skills) { if (!skills.has(s)) err(f, `unknown skill ${s}`); allSkillUse.set(s, (allSkillUse.get(s) ?? 0) + 1); }
    for (const p of it.target_phonemes) checkPhone(f, p);
    // phones: every token valid, joined strings consistent, words in the lexicon with matching phones
    for (const a of ["us", "uk"]) {
      toks(it.phones[a].replace(/ \/ /g, " ")).forEach((t) => checkToken(`${f} phones.${a}`, t));
      const joined = it.words.map((w) => w[a]).join(it.kind === "minimal_pair" ? " / " : " ");
      if (joined !== it.phones[a]) err(f, `phones.${a} does not equal the joined word phones`);
    }
    const textWords = it.text.toLowerCase().replace(/\([^)]*\)/g, " ").match(/[a-z']+/g) ?? [];
    if (textWords.join(" ") !== it.words.map((w) => w.word).join(" ")) err(f, "words[] does not match text");
    for (const w of it.words) {
      const le = lexicon[w.word];
      if (!le) err(f, `word '${w.word}' is not in lexicon_subset.json`);
      else if (w.variant !== undefined && (le.variants?.[String(w.variant)]?.us !== w.us || le.variants?.[String(w.variant)]?.uk !== w.uk)) {
        if (!(le.us === w.us && le.uk === w.uk)) err(f, `word '${w.word}' variant ${w.variant} differs from lexicon_subset.json variants`);
      } else if (w.variant === undefined && (le.us !== w.us || le.uk !== w.uk)) err(f, `word '${w.word}' phones differ from lexicon_subset.json`);
      // The healthcare track needs a few words the general blocklist keeps out (clinical use only; see p2_items.py HEALTH_OK).
      if (block.has(w.word) && !(it.meta?.track === "healthcare" && HEALTH_OK.has(w.word))) err(f, `blocked word '${w.word}'`);
      if (w.uk_needs_review !== true) err(f, "UK variants are rule-derived and must keep uk_needs_review=true until a person reviews them");
    }
    // per-kind rules
    if (it.kind === "sentence" && !(it.words.length >= 4 && it.words.length <= 12)) err(f, "sentence must have 4-12 words");
    if (it.kind === "phrase" && !(it.words.length >= 2 && it.words.length <= 6)) err(f, "phrase must have 2-6 words");
    if ((it.kind === "word" || it.kind === "perception") && it.words.length !== 1) err(f, `${it.kind} item must have one word`);
    if (it.kind === "perception") {
      const ch = it.meta?.choices, ai = it.meta?.answer_index;
      if (!ch || ai === undefined || ch[ai] !== it.words[0].word || it.text !== it.words[0].word) err(f, "perception: meta.choices[answer_index] must be the played word (text)");
      else if (!it.pair || [...ch].sort().join() !== [...it.pair.words].sort().join()) err(f, "perception: choices must be the pair's two words");
    }
    {
      const m = it.meta ?? {};
      const nw = it.words.length;
      if (m.sentence_stress) {
        if (!m.sentence_stress.every((i) => i < nw)) err(f, "meta.sentence_stress index out of range");
        if (m.nuclear_stress === undefined || !m.sentence_stress.includes(m.nuclear_stress)) err(f, "meta.nuclear_stress must be one of sentence_stress");
        if (it.primary_skill !== "rhythm:sentence") err(f, "sentence_stress items must use rhythm:sentence");
      }
      if (m.connected_speech) {
        const cs = m.connected_speech;
        toks(cs.expected_phones.us).forEach((t) => checkToken(`${f} expected_phones`, t));
        const idx = [...(cs.linking ?? []).flat(), ...(cs.schwa ?? []), ...(cs.glide ?? []).map((g) => g.after), ...(cs.reduction ?? []).flatMap((r) => r.words), ...(cs.elision ?? []).flatMap((r) => r.words), ...(cs.assimilation ?? []).flatMap((r) => r.words)];
        if (!idx.every((i) => i < nw)) err(f, "connected_speech word index out of range");
        for (const t of cs.types) if (!(cs[t]?.length > 0)) err(f, `connected_speech.types lists ${t} but it has no entries`);
        if (!it.skills.includes("rhythm:sentence")) err(f, "connected-speech items must carry rhythm:sentence");
      }
      if (m.lexical_stress) {
        const ls = m.lexical_stress;
        const pats = it.words.map((w) => toks(w.us).filter(isV).map((t) => t.slice(-1)).join(""));
        if (ls.patterns.join() !== pats.join()) err(f, `meta.lexical_stress.patterns ${ls.patterns} do not match the phones ${pats}`);
        if (ls.primary_syllables.some((s, i) => pats[i][s - 1] !== "1")) err(f, "meta.lexical_stress.primary_syllables does not point at a stress-1 vowel");
      }
    }
    if (it.kind === "minimal_pair") {
      if (it.words.length !== 2 || !it.pair || it.pair.words.join() !== it.words.map((w) => w.word).join()) err(f, "minimal_pair needs exactly two words matching pair.words");
      else {
        const [x, y] = it.words.map((w) => toks(w.us));
        const { a, b } = it.pair.contrast;
        let ok = false;
        if (it.pair.contrast.position === "stress") {
          const pats = it.words.map((w) => toks(w.us).filter(isV).map((t) => t.slice(-1)).join(""));
          ok = pats[0] === a && pats[1] === b && a !== b && it.primary_skill === "stress:lexical";
        } else if (b === null) ok = x.length === y.length + 1 && x.slice(0, -1).join() === y.join() && baseOf(x.at(-1)) === a;
        else if (x.length === y.length) {
          const d = x.map((t, i) => i).filter((i) => x[i] !== y[i]);
          ok = d.length === 1 && baseOf(x[d[0]]) === a && baseOf(y[d[0]]) === b;
        }
        if (!ok) err(f, `words do not differ by exactly the stated contrast ${a}-${b}`);
        if (!(it.skills[0].startsWith("contrast:") || it.pair.contrast.position === "coda" || it.pair.contrast.position === "stress")) err(f, "minimal pair must have a contrast skill (or a coda skill for deletion pairs)");
      }
    }
    // each target skill must be exercised by the phones
    const wordToks = it.words.map((w) => toks(w.us));
    const has = (pred) => wordToks.some((ws) => ws.some((t, i) => pred(t, i, ws)));
    for (const s of it.skills) {
      const m = skillRe.exec(s);
      if (!m) continue;
      const explicit = s === it.primary_skill;
      if (m[2]) {
        const X = m[2], ctx = m[4];
        const ok = !ctx ? has((t) => baseOf(t) === X)
          : ctx === "coda" ? has((t, i, ws) => baseOf(t) === X && i === ws.length - 1)
          : ctx === "onset" ? has((t, i, ws) => baseOf(t) === X && ws.slice(0, i).every((q) => !isV(q)))
          : ctx === "cluster" ? has((t, i, ws) => baseOf(t) === X && ((i > 0 && !isV(ws[i - 1])) || (i + 1 < ws.length && !isV(ws[i + 1]))))
          : has((t) => baseOf(t) === X && t.endsWith("0"));
        if (!ok && (explicit || ctx === undefined)) err(f, `skill ${s} is not exercised by the phones`);
        else if (!ok && ctx) err(f, `skill ${s} is not exercised by the phones`);
      } else if (m[5]) {
        const ok = it.kind === "minimal_pair" ? true : (s === it.primary_skill && (it.kind === "sentence" || it.kind === "phrase")) ? (has((t) => baseOf(t) === m[5]) && has((t) => baseOf(t) === m[6])) : has((t) => baseOf(t) === m[5] || baseOf(t) === m[6]);
        if (!ok) err(f, `skill ${s} is not exercised by the phones`);
      } else if (s === "stress:lexical") {
        if (!wordToks.some((ws) => ws.filter(isV).length >= 2)) err(f, "stress:lexical needs a polysyllabic word");
      } else if (s === "rhythm:sentence") {
        if (it.kind !== "sentence" && it.kind !== "phrase") err(f, "rhythm:sentence only applies to sentences and phrases");
      }
    }
    const tp = new Set(); for (const s of [it.primary_skill]) for (const p of skills.get(s)?.phonemes ?? []) tp.add(p);
    for (const p of tp) if (!it.target_phonemes.includes(p)) err(f, `target_phonemes must include ${p} (from primary skill)`);
    if (it.reference_audio.slice().sort().join() !== "uk,us") err(f, "reference_audio must list us and uk");
  }
  // Phase 1 IDs must be unchanged
  const p1 = fs.readFileSync(path.join(root, "tools/bank_src/phase1_ids.txt"), "utf8").split("\n").filter((l) => l && !l.startsWith("#")).map((l) => l.split(" "));
  const byCid = new Map(items.map((i) => [i.content_id, i.id]));
  for (const [c, id] of p1) if (byCid.get(c) !== id) err("bank", `Phase 1 item ${c} is missing or its id changed`);
  if (items.length < MIN_ITEMS) err("bank", `expected at least ${MIN_ITEMS} items, found ${items.length}`);
  // coverage matrix: target phone x L1, every cell >= MIN_CELL (counts as in build_bank.py: tagged for the L1, or a phone no profile flags for the L1)
  const matrix = {};
  let minCell = Infinity;
  for (const p of phones) {
    matrix[p] = {};
    for (const l of LAUNCH_L1S) {
      const n = items.filter((i) => i.target_phonemes.includes(p) && (i.l1_tags.includes(l) || !flagged[l].has(p))).length;
      matrix[p][l] = n;
      minCell = Math.min(minCell, n);
      if (n < MIN_CELL) err("bank coverage", `phone ${p} x L1 ${l} has ${n} items (< ${MIN_CELL})`);
    }
  }
  try {
    const cov = JSON.parse(read("bank/coverage.json"));
    if (JSON.stringify(cov.coverage_matrix) !== JSON.stringify(matrix)) err("bank/coverage.json", "coverage_matrix is stale: run content/tools/build_bank.py");
    if (cov.total_items !== items.length) err("bank/coverage.json", "total_items is stale: run content/tools/build_bank.py");
  } catch (e) { err("bank/coverage.json", `unreadable: ${e.message}`); }
  counts.total = items.length;
  counts.min_cell = minCell;
  // reference audio manifest
  const mpath = argVal("--audio-manifest") ?? path.resolve(root, "../ml/tts/out/manifest.json");
  let audioMsg = "audio manifest: not checked (not found; run ml/tts/generate.py)";
  if (fs.existsSync(mpath)) {
    const man = JSON.parse(fs.readFileSync(mpath, "utf8"));
    const have = new Set((man.entries ?? []).map((e) => `${e.content_id}|${e.accent}`));
    let missing = 0;
    for (const it of items) for (const a of ["us", "uk"]) if (!have.has(`${it.content_id}|${a}`)) { if (missing++ < 5) err("audio manifest", `missing ${it.content_id} ${a}`); }
    if (missing > 5) err("audio manifest", `... ${missing} entries missing in total`);
    for (const e of man.entries ?? []) {
      if (!cids.has(e.content_id)) err("audio manifest", `unknown content_id ${e.content_id}`);
      if (e.placeholder_not_for_release !== true && e.backend === "macos-say") err("audio manifest", `${e.content_id} say output must carry placeholder_not_for_release: true`);
      if (!(e.duration_ms > 0)) err("audio manifest", `${e.content_id} bad duration`);
    }
    audioMsg = `audio manifest: ${(man.entries ?? []).length} entries, ${missing} missing`;
  } else if (args.includes("--require-audio")) err("audio manifest", `not found at ${mpath}`);
  console.log(`bank: ${JSON.stringify(counts)} lexicon_words=${Object.keys(lexicon).length} ${audioMsg}`);
}

console.log(`phones=${phones.size} skills=${skills.size} sources=${Object.keys(sources).length} profiles=${files.length} profile_entries=${entries} citation_TODOs=${todo}`);
console.log(perL1.join("\n"));
if (errors.length) { console.error(`\n${errors.length} error(s):\n` + errors.join("\n")); process.exit(1); }
console.log("content OK");
