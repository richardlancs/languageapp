import { useState } from 'react';
import { useNavigate } from 'react-router';
import { RadioCards, Steps } from '../components/ui';
import { useOnboarding } from './OnboardingContext';
import { LAUNCH_L1S, OTHER_L1S } from './options';
import { useT } from '../i18n/useT';
import { useResumeGuard, useResumeJump } from './useResume';
import styles from './Onboarding.module.css';

export function LanguageStep() {
  const { draft, update } = useOnboarding();
  const { t } = useT();
  const nav = useNavigate();
  const isLaunch = (c: string | null) => !!c && LAUNCH_L1S.some((l) => l.code === c);
  const [choice, setChoice] = useState<string | null>(draft.l1 ? (isLaunch(draft.l1) ? draft.l1 : 'other') : null);
  const [other, setOther] = useState<string>(draft.l1 && !isLaunch(draft.l1) ? draft.l1 : '');
  const [error, setError] = useState<string | null>(null);
  useResumeJump();
  const lost = useResumeGuard('/onboarding/language');
  if (lost) return null;

  const options = [
    ...LAUNCH_L1S.map((l) => ({ value: l.code, label: l.native, sub: l.english, lang: l.lang })),
    { value: 'other', label: t('onboarding.language.other'), sub: t('onboarding.language.otherSub') },
  ];

  function next() {
    const l1 = choice === 'other' ? other : choice;
    if (!l1) {
      setError(choice === 'other' ? t('onboarding.language.errorOther') : t('onboarding.language.errorNone'));
      return;
    }
    update({ l1 });
    nav('/onboarding/goal');
  }

  return (
    <section aria-labelledby="lang-h">
      <Steps current={1} total={4} />
      <h1 id="lang-h">{t('onboarding.language.title')}</h1>
      <p className="lead">{t('onboarding.language.lead')}</p>
      <RadioCards legend={t('onboarding.language.legend')} legendHidden name="l1" options={options} value={choice} onChange={(v) => { setChoice(v); setError(null); }} />
      {choice === 'other' ? (
        <div className="field" style={{ marginTop: 16 }}>
          <label htmlFor="l1-other">{t('onboarding.language.otherLabel')}</label>
          <select
            id="l1-other"
            className={styles.otherList}
            size={6}
            value={other}
            onChange={(e) => { setOther(e.target.value); setError(null); }}
          >
            {OTHER_L1S.map((l) => (
              <option key={l.code} value={l.code}>
                {l.native === l.english ? l.native : `${l.native} (${l.english})`}
              </option>
            ))}
          </select>
          <span className="hint">{t('onboarding.language.otherHint')}</span>
        </div>
      ) : null}
      <p className="muted">{t('onboarding.language.appLanguageHint')}</p>
      {error ? (
        <p className="field-error" role="alert" style={{ color: 'var(--color-verdict-miss)' }}>
          {error}
        </p>
      ) : null}
      <div className="actions">
        <button type="button" className="btn primary" onClick={next}>
          {t('common.continue')}
        </button>
      </div>
    </section>
  );
}
