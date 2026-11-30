import { useState } from 'react';
import { useT } from '../i18n/useT';
import { loadStrictness, saveStrictness, STRICTNESS_LEVELS, type Strictness } from './strictness';

/** How strict feedback should be: moves the verdict thresholds only, never the model. */
export function StrictnessPicker({ value: server, onSave }: { value?: Strictness; onSave?: (s: Strictness) => Promise<unknown> } = {}) {
  const { t } = useT();
  const [local, setLocal] = useState<Strictness>(loadStrictness);
  const value = server ?? local;
  function choose(s: Strictness) {
    setLocal(s);
    saveStrictness(s);
    // A failed save leaves the server value showing, so the choice visibly reverts.
    if (onSave) onSave(s).catch(() => undefined);
  }
  return (
    <fieldset className="stack" style={{ border: 0, padding: 0, margin: 0 }}>
      <legend className="visually-hidden">{t('strictness.legend')}</legend>
      {STRICTNESS_LEVELS.map((s) => (
        <div key={s} style={{ display: 'flex', gap: 12, alignItems: 'flex-start' }}>
          <input
            type="radio"
            id={`strictness-${s}`}
            name="strictness"
            value={s}
            checked={value === s}
            onChange={() => choose(s)}
            aria-describedby={`strictness-${s}-help`}
            style={{ marginTop: 4 }}
          />
          <div>
            <label htmlFor={`strictness-${s}`} style={{ fontWeight: 600, cursor: 'pointer' }}>
              {t(`strictness.${s}.label`)}
            </label>
            <div id={`strictness-${s}-help`} className="muted">
              {t(`strictness.${s}.help`)}
            </div>
          </div>
        </div>
      ))}
      <p className="muted" role="status" style={{ margin: 0 }}>
        {t('strictness.note')}
      </p>
    </fieldset>
  );
}
