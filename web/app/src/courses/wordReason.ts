import { t } from '../i18n/i18n';
import type { PracticeReason, PracticeWord } from './api';

/**
 * Plain spellings for ARPAbet phones, so a reason reads "the /th/ sound" rather than "TH".
 * Learners see the same letters in the drill's phone hint.
 */
const SOUND: Record<string, string> = {
  TH: 'th',
  DH: 'th',
  R: 'r',
  L: 'l',
  V: 'v',
  W: 'w',
  F: 'f',
  S: 's',
  Z: 'z',
  SH: 'sh',
  ZH: 'zh',
  CH: 'ch',
  JH: 'j',
  NG: 'ng',
  IY: 'ee',
  IH: 'i',
  EH: 'e',
  AE: 'a',
  AH: 'uh',
  AA: 'ah',
  AO: 'aw',
  UW: 'oo',
  UH: 'u',
  ER: 'er',
};

export function soundName(phone: string): string {
  const p = phone.replace(/[0-2]$/, '').toUpperCase();
  return `/${SOUND[p] ?? p.toLowerCase()}/`;
}

const DAY_MS = 86_400_000;

/** Whole days between an ISO time and now (0 = today). */
export function daysSince(iso: string, now: number): number {
  return Math.max(0, Math.floor((now - new Date(iso).getTime()) / DAY_MS));
}

type Why = Exclude<PracticeReason, 'weak_phones'>;

function whyText(r: Why, w: Pick<PracticeWord, 'last_practiced_at'>, now: number): string {
  switch (r) {
    case 'recent_misses':
      return t('words.reason.misses');
    case 'not_practiced_lately': {
      if (!w.last_practiced_at) return t('words.reason.lately');
      const d = daysSince(w.last_practiced_at, now);
      return d >= 7 ? t('words.reason.notThisWeek') : t('words.reason.daysAgo', { days: d });
    }
    case 'l1_pattern':
      return t('words.reason.l1');
    case 'new_word':
    default:
      return t('words.reason.new');
  }
}

/**
 * One short, kind reason per word that names the sound when there is one, and adds why now:
 * "The /r/ sound", "Last practiced 3 days ago · the /r/ sound", "New for you · the /th/ sound".
 * No invented numbers: counts and days come from the API.
 */
/** The two halves the card shows: the sound as a chip, and why now on one line. */
export function wordReasonParts(
  w: Pick<PracticeWord, 'reason' | 'weak_phones' | 'last_practiced_at' | 'attempts'> & { reasons?: PracticeReason[]; kind?: PracticeWord['kind']; word?: string },
  now = Date.now(),
): { sound: string | null; why: string } {
  return { sound: soundTag(w), why: whyOf(w, now) };
}

/**
 * The sound chip: one sound for a word, both sounds for a pair ("right / light" -> "/r/ vs /l/",
 * in the order they appear in the pair).
 */
export function soundTag(w: Pick<PracticeWord, 'weak_phones'> & { kind?: PracticeWord['kind']; word?: string }): string | null {
  const [a, b] = w.weak_phones;
  if (!a) return null;
  if (w.kind === 'minimal_pair' && b && a !== b) {
    const first = (w.word ?? '').toLowerCase().split('/')[0].trim();
    const letter = (p: string) => soundName(p).replace(/\//g, '');
    const [x, y] = first && !first.startsWith(letter(a)) && first.startsWith(letter(b)) ? [b, a] : [a, b];
    return t('words.pairSound', { a: soundName(x), b: soundName(y) });
  }
  return soundName(a);
}

function whyOf(w: Pick<PracticeWord, 'reason' | 'last_practiced_at'> & { reasons?: PracticeReason[] }, now: number): string {
  const order = [w.reason, ...(w.reasons ?? [])];
  const why = order.find((r): r is Why => r !== 'weak_phones');
  return why ? whyText(why, w, now) : t('words.reason.soundGeneric');
}

export function wordReason(
  w: Pick<PracticeWord, 'reason' | 'weak_phones' | 'last_practiced_at' | 'attempts'> & { reasons?: PracticeReason[] },
  now = Date.now(),
): string {
  const sound = w.weak_phones[0] ? soundName(w.weak_phones[0]) : null;
  const order = [w.reason, ...(w.reasons ?? [])];
  const why = order.find((r): r is Why => r !== 'weak_phones');
  if (w.reason === 'l1_pattern' && sound) return t('words.reason.l1Sound', { sound });
  if (!why) return sound ? t('words.reason.sound', { sound }) : t('words.reason.soundGeneric');
  const text = whyText(why, w, now);
  return sound ? t('words.reason.with', { why: text, sound }) : text;
}
