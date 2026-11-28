import type { ItemKind } from '../api/types';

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
  return rest.replace(/_/g, ' ');
}
