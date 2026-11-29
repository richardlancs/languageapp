import { useId } from 'react';
import { useAuth } from '../auth/AuthContext';
import { chooseLocale } from '../i18n/LocaleSwitcher';
import { isUiLocale, LOCALES } from '../i18n/locales';
import { useT } from '../i18n/useT';
import s from './LanguagePill.module.css';

/** Short form for small screens: the language code, or the script's own character for Chinese. */
function shortName(tag: string) {
  if (tag === 'zh-Hans') return '简';
  if (tag === 'zh-Hant') return '繁';
  return tag.slice(0, 2).toUpperCase();
}

/**
 * The language choice in the guest header (landing, sign up, log in): a pill with a globe and the
 * language's own name ("English", "Tiếng Việt"), or just its code below 480 px ("EN", "VI").
 * The control itself is the native select laid invisibly over the pill, so the menu, the
 * keyboard, the label ("Language") and the full names ("Tiếng Việt (Vietnamese)") stay native.
 */
export function LanguagePill() {
  const { t, locale } = useT();
  const { me, updateMe } = useAuth();
  const id = useId();
  const current = LOCALES.find((l) => l.tag === locale) ?? LOCALES[0];
  return (
    <div className={s.pill}>
      <label htmlFor={id} className="visually-hidden">
        {t('locale.label')}
      </label>
      <span className={s.face} aria-hidden="true">
        <svg className={s.globe} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round">
          <circle cx="12" cy="12" r="8.5" />
          <path d="M3.5 12h17M12 3.5c2.4 2.5 3.5 5.3 3.5 8.5s-1.1 6-3.5 8.5c-2.4-2.5-3.5-5.3-3.5-8.5s1.1-6 3.5-8.5z" />
        </svg>
        <span className={s.long} lang={current.tag}>
          {current.native}
        </span>
        <span className={s.short} lang={current.tag}>
          {shortName(current.tag)}
        </span>
        <span className={s.chevron} />
      </span>
      <select
        id={id}
        className={s.select}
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
