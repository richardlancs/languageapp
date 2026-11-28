import { useEffect, useId, useRef } from 'react';
import { useAuth } from '../auth/AuthContext';
import { getLocale, setLocale } from './i18n';
import { isUiLocale, LOCALES, type UiLocale } from './locales';
import { useT } from './useT';

/** Switches the UI language now and, when signed in, saves it as `Me.ui_locale`. */
export async function chooseLocale(tag: UiLocale, save?: (tag: UiLocale) => Promise<unknown>) {
  await setLocale(tag);
  if (save) {
    try {
      await save(tag);
    } catch {
      // the local choice still applies; it is saved on the next successful change
    }
  }
}

/** Labelled native select: each language name in its own script (with `lang`). */
export function LocaleSwitcher({ compact }: { compact?: boolean }) {
  const { t, locale } = useT();
  const { me, updateMe } = useAuth();
  const id = useId();
  return (
    <div className={compact ? 'locale-switch compact' : 'locale-switch'}>
      <label htmlFor={id} className={compact ? 'visually-hidden' : undefined}>
        {t('locale.label')}
      </label>
      <select
        id={id}
        value={locale}
        data-testid="locale-switcher"
        onChange={(e) => {
          const v = e.target.value;
          if (isUiLocale(v)) void chooseLocale(v, me ? (tag) => updateMe({ ui_locale: tag }) : undefined);
        }}
      >
        {LOCALES.map((l) => (
          <option key={l.tag} value={l.tag} lang={l.tag}>
            {l.native === l.english ? l.native : `${l.native} (${l.english})`}
          </option>
        ))}
      </select>
    </div>
  );
}

/** Applies `Me.ui_locale` once per signed-in learner (the saved preference wins over the browser). */
export function LocaleSync() {
  const { me } = useAuth();
  const applied = useRef<string | null>(null);
  useEffect(() => {
    if (!me || applied.current === me.id) return;
    applied.current = me.id;
    if (me.ui_locale && me.ui_locale !== getLocale()) void setLocale(me.ui_locale);
  }, [me]);
  return null;
}
