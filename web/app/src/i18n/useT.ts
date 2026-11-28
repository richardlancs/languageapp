import { useSyncExternalStore } from 'react';
import { getLocale, setLocale, subscribe, t } from './i18n';
import type { UiLocale } from './locales';

/**
 * Re-renders the component when the UI language changes. Returns `t` (stable) and the locale.
 * Usage: `const { t } = useT(); <h1>{t('today.title')}</h1>`.
 */
export function useT(): { t: typeof t; locale: UiLocale; setLocale: typeof setLocale } {
  const locale = useSyncExternalStore(subscribe, getLocale, getLocale);
  return { t, locale, setLocale };
}
