import { t } from '../i18n/i18n';
import type { PracticeWord } from './api';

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

/**
 * One short, kind reason per word, from the engine's strongest reason:
 * "The /r/ sound", "Tricky in your last few tries", "Not practiced this week".
 * No invented numbers: counts and days come from the API.
 */
export function wordReason(w: Pick<PracticeWord, 'reason' | 'weak_phones' | 'last_practiced_at' | 'attempts'>, now = Date.now()): string {
  const sound = w.weak_phones[0] ? soundName(w.weak_phones[0]) : null;
  switch (w.reason) {
    case 'weak_phones':
      return sound ? t('words.reason.sound', { sound }) : t('words.reason.soundGeneric');
    case 'recent_misses':
      return t('words.reason.misses');
    case 'not_practiced_lately': {
      if (!w.last_practiced_at) return t('words.reason.lately');
      const d = daysSince(w.last_practiced_at, now);
      return d >= 7 ? t('words.reason.notThisWeek') : t('words.reason.daysAgo', { days: d });
    }
    case 'l1_pattern':
      return sound ? t('words.reason.l1Sound', { sound }) : t('words.reason.l1');
    case 'new_word':
    default:
      return sound ? t('words.reason.newSound', { sound }) : t('words.reason.new');
  }
}
