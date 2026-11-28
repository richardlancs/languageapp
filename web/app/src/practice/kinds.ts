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
