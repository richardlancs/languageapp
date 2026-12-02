import { useState, type FormEvent } from 'react';
import { Navigate, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { ConsentDecision } from '../api/types';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, Steps, Switch } from '../components/ui';
import { Icon } from '../components/Icon';
import { config } from '../config';
import { useOnboarding } from './OnboardingContext';
import { useT } from '../i18n/useT';
import { CONSENTS, type OptionalConsent } from './options';
import { useResumeGuard } from './useResume';
import styles from './Onboarding.module.css';

export function ConsentStep() {
  const { me, register, updateMe } = useAuth();
  const { t } = useT();
  const { draft, update, password, clear, setFinishing } = useOnboarding();
  const nav = useNavigate();
  const adult = draft.adult;
  const setAdult = (v: boolean) => update({ adult: v });
  const [ageError, setAgeError] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; detail: string | null } | null>(null);

  const signingUp = !me;
  // Reload on this step: the answers are restored, but the password is not stored, so ask for it again.
  const lostPassword = useResumeGuard('/onboarding/consent');
  if (lostPassword) return null;
  if (signingUp && !draft.email) return <Navigate to="/signup" replace />;
  if (!draft.l1 && !me?.l1) return <Navigate to="/onboarding/language" replace />;

  const decisions = (): ConsentDecision[] =>
    CONSENTS.map((c) => ({
      type: c.type,
      policy_version: config.policyVersion,
      granted: c.required ? true : draft.optional[c.type as OptionalConsent],
    }));

  async function submit(e: FormEvent) {
    e.preventDefault();
    const ageOk = adult || (!!me && me.age_confirmed);
    if (!ageOk) {
      setAgeError(true);
      document.getElementById('age-confirm')?.focus();
      return;
    }
    setBusy(true);
    setError(null);
    setFinishing(true);
    try {
      if (signingUp) {
        await register({
          email: draft.email,
          password,
          display_name: draft.displayName || null,
          l1: draft.l1 as string,
          target_accent: draft.accent,
          age_confirmed: true,
          consents: decisions(),
        });
        if (draft.goal) await updateMe({ goals: [draft.goal] }).catch(() => undefined);
      } else {
        await updateMe({
          ...(draft.l1 ? { l1: draft.l1 } : {}),
          target_accent: draft.accent,
          ...(draft.goal ? { goals: [draft.goal] } : {}),
          ...(me && !me.age_confirmed ? { age_confirmed: true as const } : {}),
          consents: decisions(),
        });
      }
      clear();
      // finishing is cleared by the mic step once it has mounted
      nav('/onboarding/mic', { replace: true });
    } catch (err) {
      setFinishing(false);
      const a = toApiError(err);
      const field = a.code === 'email_taken' ? 'email' : a.fieldError('/password') ? 'password' : a.fieldError('/email') ? 'email' : null;
      if (signingUp && field) {
        const message =
          a.code === 'email_taken' ? t('onboarding.consent.emailTaken') : (a.fieldError(`/${field}`) as string);
        nav('/signup', { state: { error: { field, message } } });
        return;
      }
      setError({ code: a.code, detail: a.problem?.detail ?? null });
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-labelledby="consent-h">
      <Steps current={3} total={4} />
      <h1 id="consent-h">{t('onboarding.consent.title')}</h1>
      <p className="lead">{t('onboarding.consent.lead')}</p>
      <form onSubmit={submit} noValidate>
        <h2>{t('onboarding.consent.required')}</h2>
        <ul className={styles.required}>
          {CONSENTS.filter((c) => c.required).map((c) => (
            <li key={c.type} className={`card ${styles.requiredRow}`}>
              <span className={styles.mark} aria-hidden="true">
                <Icon name="check" />
              </span>
              <div>
                <strong>{c.title}</strong> <span className={styles.requiredTag}>{t('ui.switch.required')}</span>
                <div className="muted">
                  {c.body}{' '}
                  {c.link ? (
                    <a className={styles.link} href={c.link.href} target="_blank" rel="noreferrer">
                      {c.link.text}
                    </a>
                  ) : null}
                </div>
              </div>
            </li>
          ))}
        </ul>
        <h2>{t('onboarding.consent.optional')}</h2>
        <div className={styles.switches}>
        {CONSENTS.filter((c) => !c.required).map((c) => (
          <Switch
            key={c.type}
            checked={draft.optional[c.type as OptionalConsent]}
            onChange={(v) => update({ optional: { ...draft.optional, [c.type]: v } })}
            label={c.title}
            description={c.body}
          />
        ))}
        </div>
        <h2>{t('onboarding.consent.age')}</h2>
        {me?.age_confirmed ? (
          <p className="muted">{t('onboarding.consent.ageConfirmed')}</p>
        ) : (
          <div>
            <label className="check">
              <input
                id="age-confirm"
                type="checkbox"
                checked={adult}
                onChange={(e) => {
                  setAdult(e.target.checked);
                  setAgeError(false);
                }}
                aria-invalid={ageError || undefined}
                aria-describedby={ageError ? 'age-err' : undefined}
              />
              <span>{t('onboarding.consent.ageCheck')}</span>
            </label>
            {ageError ? (
              <p id="age-err" className="field-error" style={{ color: 'var(--color-verdict-miss)', margin: 0 }}>
                {t('onboarding.consent.ageError')}
              </p>
            ) : null}
          </div>
        )}
        {error ? <ErrorNotice code={error.code} detail={error.detail} /> : null}
        <div className="actions">
          <button type="button" className="btn" onClick={() => nav('/onboarding/goal')}>
            {t('common.back')}
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? t('common.saving') : t('onboarding.consent.submit')}
          </button>
        </div>
      </form>
    </section>
  );
}
