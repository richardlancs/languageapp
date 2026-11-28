import type { Accent, ConsentType } from '../api/types';

export interface L1Option {
  code: string;
  native: string;
  english: string;
  lang: string;
}

/** Launch L1s, each written in its own script (components.md, L1 picker). */
export const LAUNCH_L1S: L1Option[] = [
  { code: 'zh', native: '普通话', english: 'Mandarin', lang: 'zh-Hans' },
  { code: 'yue', native: '廣東話', english: 'Cantonese', lang: 'yue-Hant' },
  { code: 'ja', native: '日本語', english: 'Japanese', lang: 'ja' },
  { code: 'ko', native: '한국어', english: 'Korean', lang: 'ko' },
  { code: 'vi', native: 'Tiếng Việt', english: 'Vietnamese', lang: 'vi' },
  { code: 'hi', native: 'हिन्दी', english: 'Hindi', lang: 'hi' },
];

/** "Other": ISO 639 codes so the value still matches the L1Code pattern. */
export const OTHER_L1S: { code: string; english: string }[] = [
  { code: 'ar', english: 'Arabic' },
  { code: 'bn', english: 'Bengali' },
  { code: 'my', english: 'Burmese' },
  { code: 'fr', english: 'French' },
  { code: 'de', english: 'German' },
  { code: 'id', english: 'Indonesian' },
  { code: 'km', english: 'Khmer' },
  { code: 'ms', english: 'Malay' },
  { code: 'ne', english: 'Nepali' },
  { code: 'fa', english: 'Persian' },
  { code: 'pt', english: 'Portuguese' },
  { code: 'ru', english: 'Russian' },
  { code: 'es', english: 'Spanish' },
  { code: 'tl', english: 'Tagalog' },
  { code: 'ta', english: 'Tamil' },
  { code: 'te', english: 'Telugu' },
  { code: 'th', english: 'Thai' },
  { code: 'tr', english: 'Turkish' },
  { code: 'ur', english: 'Urdu' },
];

export const GOALS = [
  { value: 'job_interviews', label: 'Job interviews' },
  { value: 'exam', label: 'An exam (IELTS, TOEFL)' },
  { value: 'work_meetings', label: 'Speaking at work' },
  { value: 'travel', label: 'Travel and everyday life' },
] as const;
export type Goal = (typeof GOALS)[number]['value'];

export const ACCENTS: { value: Accent; label: string }[] = [
  { value: 'us', label: 'American (US)' },
  { value: 'uk', label: 'British (UK)' },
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
  { type: 'terms_of_service', title: 'Terms of service', body: 'The rules for using Clearspeak.', required: true, link: { href: '/legal/terms', text: 'Read the terms' } },
  { type: 'privacy_policy', title: 'Privacy policy', body: 'What we collect and why.', required: true, link: { href: '/legal/privacy', text: 'Read the policy' } },
  {
    type: 'audio_processing',
    title: 'Process my recordings to score them',
    body: 'Your audio is analysed on our servers to give you feedback. Without this we cannot score you.',
    required: true,
  },
  {
    type: 'audio_storage',
    title: 'Keep my recordings',
    body: 'So you can replay old attempts and hear your progress. Off means your audio is deleted after scoring.',
    required: false,
  },
  {
    type: 'model_training',
    title: 'Help improve the scoring',
    body: 'Let us use your recordings to train our models. Off means they are never used for training.',
    required: false,
  },
  {
    type: 'analytics',
    title: 'Usage analytics',
    body: 'Anonymous information about how you use the app, so we can fix problems. No audio is included.',
    required: false,
  },
];

export type OptionalConsent = 'audio_storage' | 'model_training' | 'analytics';
