import type { Accent, Item, ItemKind } from '../api/types';
import { t } from '../i18n/i18n';
import { phonesIpa } from '../i18n/phones';
import { skillName } from '../i18n/skillName';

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

/**
 * The focus skill in the drill header. A rhythm skill is trained on sentences, which the header's
 * kind label already says ("Sentence"), so it is not repeated there.
 */
export function drillFocusLabel(item: Pick<Item, 'type' | 'primary_skill'>): string | null {
  if (!item.primary_skill) return null;
  const [kind, rest = ''] = item.primary_skill.split(':');
  if (kind === 'rhythm' && rest === item.type) return null;
  return skillName(item.primary_skill) || null;
}

/**
 * Phonetic hint for the prompt in the learner's target accent, as IPA: per word from `item.words`
 * ("θ ɪ ŋ k / s ɪ ŋ k" for a minimal pair, words joined by " · " otherwise).
 */
export function phonesHint(item: Item, accent: Accent): string {
  const strip = phonesIpa;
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
