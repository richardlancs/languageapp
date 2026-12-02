#!/usr/bin/env node
// Fails when a non-English UI locale has a key missing from, or a value identical to, en.json.
// Usage: node scripts/check-locales.mjs [--only=prefix1.,prefix2.] [--list]
//   --only   check just keys starting with these prefixes (default: every key)
//   --list   print offenders grouped by locale and namespace, still exit 1 if any
// Legitimate identical values (brand names, "OK", IPA, ...) go in scripts/check-locales.allowlist.json:
//   { "allow": { "<key>": ["vi", "ja"] | "*" }, "ignoreKeyPrefixes": ["_meta"] }
// No dependencies. Values with no letters (only digits, punctuation, ICU placeholders) are skipped.
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const dir = join(here, '..', 'web', 'app', 'src', 'i18n', 'locales');
const allow = JSON.parse(readFileSync(join(here, 'check-locales.allowlist.json'), 'utf8'));
const args = process.argv.slice(2);
const only = (args.find((a) => a.startsWith('--only=')) ?? '').slice(7).split(',').filter(Boolean);
const list = args.includes('--list');

const load = (tag) => JSON.parse(readFileSync(join(dir, `${tag}.json`), 'utf8'));
const en = load('en');
const ignored = (allow.ignoreKeyPrefixes ?? ['_meta']);
const keys = Object.keys(en).filter((k) => !ignored.some((p) => k.startsWith(p)) && (!only.length || only.some((p) => k.startsWith(p))));
const hasWords = (s) => typeof s === 'string' && /\p{L}/u.test(s.replace(/\{[^}]*\}/g, ''));
const allowed = (key, tag) => {
  const a = allow.allow?.[key];
  return a === '*' || (Array.isArray(a) && a.includes(tag));
};

const problems = [];
for (const file of readdirSync(dir).filter((f) => f.endsWith('.json')).sort()) {
  const tag = file.replace(/\.json$/, '');
  if (tag === 'en') continue;
  const loc = load(tag);
  for (const k of keys) {
    if (!(k in loc)) problems.push({ tag, key: k, why: 'missing' });
    else if (loc[k] === en[k] && hasWords(en[k]) && !allowed(k, tag)) problems.push({ tag, key: k, why: 'identical to English' });
  }
}

if (!problems.length) {
  console.log(`check-locales: ok (${keys.length} keys${only.length ? `, only ${only.join(' ')}` : ''})`);
  process.exit(0);
}
if (list) {
  const by = new Map();
  for (const p of problems) {
    const id = `${p.tag} ${p.key.split('.')[0]}.* (${p.why})`;
    by.set(id, (by.get(id) ?? 0) + 1);
  }
  for (const [id, n] of by) console.log(`${n}\t${id}`);
} else {
  for (const p of problems) console.log(`${p.tag}: ${p.key} ${p.why}`);
}
console.error(`check-locales: ${problems.length} problem(s). Translate them, or add real exceptions to scripts/check-locales.allowlist.json.`);
process.exit(1);
