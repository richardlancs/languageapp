/** Command palette model: entries, matching and ranking (no React, unit-tested). */
export type EntryGroup = 'actions' | 'pages' | 'courses' | 'drills' | 'speak' | 'settings';

export interface Entry {
  id: string;
  group: EntryGroup;
  label: string;
  /** Extra words that should find this entry (English and the UI language). */
  keywords?: string;
  hint?: string;
  /** `lang` for the label when it is English practice text inside another UI language. */
  lang?: string;
  to?: string;
  run?: () => void | Promise<void>;
}

export const GROUP_ORDER: EntryGroup[] = ['actions', 'pages', 'courses', 'drills', 'speak', 'settings'];

// Strip Latin accents only: Devanagari vowel signs and Japanese dakuten are letters, not decoration.
const fold = (s: string) => s.normalize('NFKD').replace(/[\u0300-\u036f]/g, '').normalize('NFC').replace(/\s+/g, ' ').toLowerCase();

/**
 * Score a query against a text: 0 = no match. Prefix of the text > start of a word > substring >
 * characters in order (fuzzy). Shorter texts win ties.
 */
export function score(query: string, text: string): number {
  const q = fold(query.trim());
  if (!q) return 1;
  const tx = fold(text);
  if (tx.startsWith(q)) return 1000 - tx.length;
  const words = tx.split(/[\s/·,()-]+/);
  if (words.some((w) => w.startsWith(q))) return 800 - tx.length;
  const at = tx.indexOf(q);
  if (at >= 0) return 600 - at - tx.length;
  // Characters in order: only for queries of 3+ characters, so "th" does not match "the light theme".
  if (q.length < 3) return 0;
  let i = 0;
  for (const ch of tx) if (ch === q[i]) i++;
  return i === q.length ? 200 - tx.length : 0;
}

export function search(entries: Entry[], query: string, limit = 40): Entry[] {
  if (!query.trim()) {
    return [...entries].sort((a, b) => GROUP_ORDER.indexOf(a.group) - GROUP_ORDER.indexOf(b.group)).filter((e) => e.group !== 'drills').slice(0, limit);
  }
  const scored = entries
    .map((e) => ({ e, s: Math.max(score(query, e.label), e.keywords ? score(query, e.keywords) - 50 : 0, e.hint ? score(query, e.hint) - 100 : 0) }))
    .filter((x) => x.s > 0);
  // Groups stay together (one heading each), ordered by their best match; best first inside a group.
  const best = new Map<EntryGroup, number>();
  for (const x of scored) best.set(x.e.group, Math.max(best.get(x.e.group) ?? 0, x.s));
  return scored
    .sort((a, b) => best.get(b.e.group)! - best.get(a.e.group)! || GROUP_ORDER.indexOf(a.e.group) - GROUP_ORDER.indexOf(b.e.group) || b.s - a.s)
    .slice(0, limit)
    .map((x) => x.e);
}

/** ARPAbet phones in skill ids ("phone:TH", "contrast:TH-S") to IPA, so typing "θ" finds TH drills. */
const IPA: Record<string, string> = {
  TH: 'θ', DH: 'ð', R: 'r ɹ', L: 'l', S: 's', Z: 'z', SH: 'ʃ', ZH: 'ʒ', V: 'v', W: 'w', F: 'f', B: 'b', P: 'p',
  NG: 'ŋ', N: 'n', M: 'm', IH: 'ɪ', IY: 'i iː', AE: 'æ', EH: 'e ɛ', AH: 'ʌ ə', UH: 'ʊ', UW: 'u uː', AA: 'ɑ', AO: 'ɔ', ER: 'ɜ ɝ',
  D: 'd', T: 't', K: 'k', G: 'ɡ g', JH: 'dʒ', CH: 'tʃ', Y: 'j', HH: 'h',
};
export function skillKeywords(skill: string | null | undefined): string | undefined {
  if (!skill) return undefined;
  const phones = skill.replace(/^[a-z]+:/, '').split('@')[0].split('-');
  return [skill, ...phones.map((p) => IPA[p.toUpperCase()]).filter(Boolean)].join(' ');
}
