import type { components } from '../api/schema';

/** UI locales (OpenAPI `UiLocale`). `en` is the source; the others are machine drafts under review. */
export type UiLocale = components['schemas']['UiLocale'];

export interface LocaleInfo {
  tag: UiLocale;
  /** Name in its own script (shown in the switcher). */
  native: string;
  /** English name, for screen readers and reviewers. */
  english: string;
}

export const LOCALES: readonly LocaleInfo[] = [
  { tag: 'en', native: 'English', english: 'English' },
  { tag: 'zh-Hans', native: '简体中文', english: 'Chinese (Simplified)' },
  { tag: 'zh-Hant', native: '繁體中文', english: 'Chinese (Traditional)' },
  { tag: 'ja', native: '日本語', english: 'Japanese' },
  { tag: 'ko', native: '한국어', english: 'Korean' },
  { tag: 'vi', native: 'Tiếng Việt', english: 'Vietnamese' },
  { tag: 'hi', native: 'हिन्दी', english: 'Hindi' },
];

export const LOCALE_TAGS: readonly UiLocale[] = LOCALES.map((l) => l.tag);

export function isUiLocale(x: unknown): x is UiLocale {
  return typeof x === 'string' && (LOCALE_TAGS as readonly string[]).includes(x);
}

/**
 * Best UI locale for one BCP 47 tag from `navigator.languages`, or null.
 * Chinese: script subtag wins; otherwise TW/HK/MO -> Traditional, everything else -> Simplified.
 */
export function matchLocale(tag: string): UiLocale | null {
  const parts = tag.replace(/_/g, '-').split('-');
  const lang = parts[0]?.toLowerCase();
  const rest = parts.slice(1).map((p) => p.toLowerCase());
  if (lang === 'zh' || lang === 'yue') {
    if (rest.includes('hant')) return 'zh-Hant';
    if (rest.includes('hans')) return 'zh-Hans';
    if (lang === 'yue' || rest.some((r) => r === 'tw' || r === 'hk' || r === 'mo')) return 'zh-Hant';
    return 'zh-Hans';
  }
  if (lang === 'en') return 'en';
  if (lang === 'ja' || lang === 'ko' || lang === 'vi' || lang === 'hi') return lang;
  return null;
}

/** First supported locale in the browser's preference list, else `en`. */
export function localeFromNavigator(languages: readonly string[] | undefined): UiLocale {
  for (const l of languages ?? []) {
    const m = matchLocale(l);
    if (m) return m;
  }
  return 'en';
}
