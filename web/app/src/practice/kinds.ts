import type { Accent, Item, ItemKind } from '../api/types';

/** Kinds the Phase 1 drill can record. `prompt` and `perception` come later. */
export const PRACTICE_KINDS: { value: ItemKind; label: string }[] = [
  { value: 'minimal_pair', label: 'Sound pairs' },
  { value: 'word', label: 'Words' },
  { value: 'phrase', label: 'Phrases' },
  { value: 'sentence', label: 'Sentences' },
];

export const KIND_LABEL: Record<ItemKind, string> = {
  minimal_pair: 'Sound pair',
  word: 'Word',
  phrase: 'Phrase',
  sentence: 'Sentence',
  prompt: 'Prompt',
  perception: 'Listening',
};

/** "contrast:TH-S" -> "TH vs S", "phone:L@onset" -> "L (onset)". */
export function skillLabel(skill: string | null): string | null {
  if (!skill) return null;
  const [kind, rest = ''] = skill.split(':');
  if (kind === 'contrast') return rest.replace('-', ' vs ');
  if (kind === 'phone') {
    const [p, ctx] = rest.split('@');
    return ctx ? `${p} (${ctx.replace(/_/g, ' ')})` : p;
  }
  if (kind === 'stress') return rest === 'lexical' ? 'Word stress' : rest === 'sentence' ? 'Sentence stress' : `Stress (${rest.replace(/_/g, ' ')})`;
  if (kind === 'rhythm') return `Rhythm (${rest.replace(/_/g, ' ')})`;
  return rest.replace(/_/g, ' ');
}

/**
 * Phonetic hint for the prompt in the learner's target accent: per word from `item.words`
 * ("TH IH NG K / S IH NG K" for a minimal pair, words joined by " · " otherwise).
 */
export function phonesHint(item: Item, accent: Accent): string {
  const strip = (s: string) => s.replace(/([A-Z]+)[0-2]/g, '$1');
  if (item.words.length > 0) {
    const sep = item.type === 'minimal_pair' ? ' / ' : ' · ';
    return item.words.map((w) => strip((accent === 'uk' && w.uk.length ? w.uk : w.us).join(' '))).join(sep);
  }
  return strip(accent === 'uk' && item.phones_uk ? item.phones_uk : item.phones);
}
