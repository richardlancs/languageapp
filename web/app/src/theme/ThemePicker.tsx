import { useT } from '../i18n/useT';
import styles from './ThemePicker.module.css';
import { THEMES, useTheme } from './theme';

/** System (default), Light or Dark. Saved on this device and applied at once. */
export function ThemePicker() {
  const { t } = useT();
  const [value, choose] = useTheme();
  return (
    <fieldset className={styles.picker}>
      <legend className="visually-hidden">{t('account.theme.legend')}</legend>
      {THEMES.map((c) => (
        <div key={c} className={styles.row}>
          <input type="radio" id={`theme-${c}`} name="theme" value={c} checked={value === c} onChange={() => choose(c)} aria-describedby={`theme-${c}-help`} />
          <div>
            <label htmlFor={`theme-${c}`}>{t(`account.theme.${c}`)}</label>
            <div id={`theme-${c}-help`} className="muted">
              {t(`account.theme.${c}Help`)}
            </div>
          </div>
        </div>
      ))}
    </fieldset>
  );
}
