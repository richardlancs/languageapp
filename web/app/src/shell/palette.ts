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

const fold = (s: string) => s.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase();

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
  let i = 0;
  for (const ch of tx) if (ch === q[i]) i++;
  return i === q.length ? 200 - tx.length : 0;
}

export function search(entries: Entry[], query: string, limit = 40): Entry[] {
  if (!query.trim()) {
    return [...entries].sort((a, b) => GROUP_ORDER.indexOf(a.group) - GROUP_ORDER.indexOf(b.group)).filter((e) => e.group !== 'drills').slice(0, limit);
  }
  return entries
    .map((e) => ({ e, s: Math.max(score(query, e.label), e.keywords ? score(query, e.keywords) - 50 : 0, e.hint ? score(query, e.hint) - 100 : 0) }))
    .filter((x) => x.s > 0)
    .sort((a, b) => b.s - a.s || GROUP_ORDER.indexOf(a.e.group) - GROUP_ORDER.indexOf(b.e.group))
    .slice(0, limit)
    .map((x) => x.e);
}
