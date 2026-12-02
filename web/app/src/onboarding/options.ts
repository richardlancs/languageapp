import type { Accent, ConsentType } from '../api/types';
import { t } from '../i18n/i18n';

// Labels are getters so they follow the active UI language.

export interface L1Option {
  code: string;
  native: string;
  english: string;
  lang: string;
}

/** Launch L1s, each written in its own script (components.md, L1 picker). */
export const LAUNCH_L1S: L1Option[] = [
  { code: 'zh', native: '普通话', get english() { return t('l1.zh'); }, lang: 'zh-Hans' },
  { code: 'yue', native: '廣東話', get english() { return t('l1.yue'); }, lang: 'yue-Hant' },
  { code: 'ja', native: '日本語', get english() { return t('l1.ja'); }, lang: 'ja' },
  { code: 'ko', native: '한국어', get english() { return t('l1.ko'); }, lang: 'ko' },
  { code: 'vi', native: 'Tiếng Việt', get english() { return t('l1.vi'); }, lang: 'vi' },
  { code: 'hi', native: 'हिन्दी', get english() { return t('l1.hi'); }, lang: 'hi' },
];

/** "Other": ISO 639 codes so the value still matches the L1Code pattern. `native` is the name in its own language. */
export const OTHER_L1S: { code: string; native: string; english: string }[] = [
  { code: 'ar', native: 'العربية', get english() { return t('l1.ar'); } },
  { code: 'bn', native: 'বাংলা', get english() { return t('l1.bn'); } },
  { code: 'my', native: 'မြန်မာဘာသာ', get english() { return t('l1.my'); } },
  { code: 'fr', native: 'Français', get english() { return t('l1.fr'); } },
  { code: 'de', native: 'Deutsch', get english() { return t('l1.de'); } },
  { code: 'id', native: 'Bahasa Indonesia', get english() { return t('l1.id'); } },
  { code: 'km', native: 'ភាសាខ្មែរ', get english() { return t('l1.km'); } },
  { code: 'ms', native: 'Bahasa Melayu', get english() { return t('l1.ms'); } },
  { code: 'ne', native: 'नेपाली', get english() { return t('l1.ne'); } },
  { code: 'fa', native: 'فارسی', get english() { return t('l1.fa'); } },
  { code: 'pt', native: 'Português', get english() { return t('l1.pt'); } },
  { code: 'ru', native: 'Русский', get english() { return t('l1.ru'); } },
  { code: 'es', native: 'Español', get english() { return t('l1.es'); } },
  { code: 'tl', native: 'Tagalog', get english() { return t('l1.tl'); } },
  { code: 'ta', native: 'தமிழ்', get english() { return t('l1.ta'); } },
  { code: 'te', native: 'తెలుగు', get english() { return t('l1.te'); } },
  { code: 'th', native: 'ไทย', get english() { return t('l1.th'); } },
  { code: 'tr', native: 'Türkçe', get english() { return t('l1.tr'); } },
  { code: 'ur', native: 'اردو', get english() { return t('l1.ur'); } },
];

export const GOALS = [
  { value: 'job_interviews', get label() { return t('onboarding.goal.job_interviews'); } },
  { value: 'exam', get label() { return t('onboarding.goal.exam'); } },
  { value: 'work_meetings', get label() { return t('onboarding.goal.work_meetings'); } },
  { value: 'healthcare', get label() { return t('onboarding.goal.healthcare'); } },
  { value: 'travel', get label() { return t('onboarding.goal.travel'); } },
] as const;
export type Goal = (typeof GOALS)[number]['value'];

export const ACCENTS: { value: Accent; label: string }[] = [
  { value: 'us', get label() { return t('onboarding.accent.us'); } },
  { value: 'uk', get label() { return t('onboarding.accent.uk'); } },
];

export interface ConsentCopy {
  type: ConsentType;
  title: string;
  body: string;
  required: boolean;
  link?: { href: string; text: string };
}

/** Plain-language consent copy. Required rows are locked on; optional rows start off. */
export const CONSENTS: ConsentCopy[] = [
  {
    type: 'terms_of_service',
    get title() { return t('consent.terms_of_service.title'); },
    get body() { return t('consent.terms_of_service.body'); },
    required: true,
    link: { href: '/legal/terms', get text() { return t('consent.terms_of_service.link'); } },
  },
  {
    type: 'privacy_policy',
    get title() { return t('consent.privacy_policy.title'); },
    get body() { return t('consent.privacy_policy.body'); },
    required: true,
    link: { href: '/legal/privacy', get text() { return t('consent.privacy_policy.link'); } },
  },
  {
    type: 'audio_processing',
    get title() { return t('consent.audio_processing.title'); },
    get body() { return t('consent.audio_processing.body'); },
    required: true,
  },
  {
    type: 'audio_storage',
    get title() { return t('consent.audio_storage.title'); },
    get body() { return t('consent.audio_storage.body'); },
    required: false,
  },
  {
    type: 'model_training',
    get title() { return t('consent.model_training.title'); },
    get body() { return t('consent.model_training.body'); },
    required: false,
  },
  {
    type: 'analytics',
    get title() { return t('consent.analytics.title'); },
    get body() { return t('consent.analytics.body'); },
    required: false,
  },
];

export type OptionalConsent = 'audio_storage' | 'model_training' | 'analytics';

/** A language as the learner should see it: in its own script first, then in the app language when that differs. */
export function l1Display(code: string | null | undefined): string | null {
  if (!code) return null;
  const l = LAUNCH_L1S.find((x) => x.code === code) ?? OTHER_L1S.find((x) => x.code === code);
  return l ? l.native : code;
}
