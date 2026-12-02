import type { Accent, Item, ItemKind } from '../api/types';
import { t } from '../i18n/i18n';

/** Kinds the Phase 1 drill can record. `prompt` and `perception` come later. */
export const PRACTICE_KINDS: { value: ItemKind; label: string }[] = [
  { value: 'minimal_pair', get label() { return t('practice.kinds.minimal_pair'); } },
  { value: 'word', get label() { return t('practice.kinds.word'); } },
  { value: 'phrase', get label() { return t('practice.kinds.phrase'); } },
  { value: 'sentence', get label() { return t('practice.kinds.sentence'); } },
];

export const KIND_LABEL: Record<ItemKind, string> = {
  get minimal_pair() { return t('practice.kind.minimal_pair'); },
  get word() { return t('practice.kind.word'); },
  get phrase() { return t('practice.kind.phrase'); },
  get sentence() { return t('practice.kind.sentence'); },
  get prompt() { return t('practice.kind.prompt'); },
  get perception() { return t('practice.kind.perception'); },
};

/** "contrast:TH-S" -> "TH vs S", "phone:L@onset" -> "L (onset)". */
export function skillLabel(skill: string | null): string | null {
  if (!skill) return null;
  const [kind, rest = ''] = skill.split(':');
  if (kind === 'contrast') {
    const i = rest.indexOf('-');
    return i < 0 ? rest : t('skill.contrast', { a: rest.slice(0, i), b: rest.slice(i + 1) });
  }
  if (kind === 'phone') {
    const [p, ctx] = rest.split('@');
    return ctx ? t('skill.phoneContext', { phone: p, context: ctx.replace(/_/g, ' ') }) : p;
  }
  if (kind === 'stress')
    return rest === 'lexical' ? t('skill.stressLexical') : rest === 'sentence' ? t('skill.stressSentence') : t('skill.stressOther', { kind: rest.replace(/_/g, ' ') });
  if (kind === 'rhythm') return t('skill.rhythm', { kind: rest.replace(/_/g, ' ') });
  return rest.replace(/_/g, ' ');
}

/**
 * The focus skill in the drill header. A rhythm skill is named after the kind of item it is
 * trained on ("Rhythm (sentence)"), which the header's kind label already says: drop it there.
 */
export function drillFocusLabel(item: Pick<Item, 'type' | 'primary_skill'>): string | null {
  const label = skillLabel(item.primary_skill);
  if (!label || !item.primary_skill) return label;
  const [kind, rest = ''] = item.primary_skill.split(':');
  if (kind === 'rhythm' && rest === item.type) return label.replace(/\s*[（(][^）)]*[）)]\s*$/, '');
  return label;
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

/**
 * The friendly form of a one-word prompt: how many syllables and which one is stressed, from the
 * stress digits of its phones (`photograph` -> 3 syllables, stress on the first). Null for
 * one-syllable words and for multi-word items.
 */
export function stressShape(item: Item, accent: Accent): { syllables: number; stressed: number } | null {
  if (item.words.length !== 1) return null;
  const w = item.words[0];
  const phones = accent === 'uk' && w.uk.length ? w.uk : w.us;
  const digits = phones.map((p) => /([0-2])$/.exec(p)?.[1]).filter((d): d is string => !!d);
  if (digits.length < 2) return null;
  const stressed = digits.indexOf('1');
  return stressed < 0 ? null : { syllables: digits.length, stressed };
}
