import { useState, type FormEvent } from 'react';
import { Navigate, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { ConsentDecision } from '../api/types';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, Steps, Switch } from '../components/ui';
import { config } from '../config';
import { useOnboarding } from './OnboardingContext';
import { CONSENTS, type OptionalConsent } from './options';

export function ConsentStep() {
  const { me, register, updateMe } = useAuth();
  const { draft, update, password, clear, setFinishing } = useOnboarding();
  const nav = useNavigate();
  const [adult, setAdult] = useState(false);
  const [ageError, setAgeError] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; detail: string | null } | null>(null);

  const signingUp = !me;
  if (signingUp && (!draft.email || !password)) return <Navigate to="/signup" replace />;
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
          a.code === 'email_taken' ? 'That email already has an account. Log in instead, or use another email.' : (a.fieldError(`/${field}`) as string);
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
      <h1 id="consent-h">Your voice, your choice</h1>
      <p className="lead">
        To give feedback we need to process your recordings. Everything else is up to you, and you can change it any time in
        Account.
      </p>
      <form onSubmit={submit} noValidate>
        <h2>Needed to use the app</h2>
        {CONSENTS.filter((c) => c.required).map((c) => (
          <Switch
            key={c.type}
            checked
            locked
            label={c.title}
            description={
              <>
                {c.body}{' '}
                {c.link ? (
                  <a href={c.link.href} target="_blank" rel="noreferrer">
                    {c.link.text}
                  </a>
                ) : null}
              </>
            }
          />
        ))}
        <h2>Optional</h2>
        {CONSENTS.filter((c) => !c.required).map((c) => (
          <Switch
            key={c.type}
            checked={draft.optional[c.type as OptionalConsent]}
            onChange={(v) => update({ optional: { ...draft.optional, [c.type]: v } })}
            label={c.title}
            description={c.body}
          />
        ))}
        <h2>Age</h2>
        {me?.age_confirmed ? (
          <p className="muted">You have confirmed you are 18 or older.</p>
        ) : !signingUp ? (
          <div className="notice">
            <p>Age confirmation for existing accounts is not available in this version yet. Contact support to finish setting up.</p>
          </div>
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
              <span>I am 18 or older.</span>
            </label>
            {ageError ? (
              <p id="age-err" className="field-error" style={{ color: 'var(--color-verdict-miss)', margin: 0 }}>
                Clearspeak is for adults. Please confirm you are 18 or older to continue.
              </p>
            ) : null}
          </div>
        )}
        {error ? <ErrorNotice code={error.code} detail={error.detail} /> : null}
        <div className="actions">
          <button type="button" className="btn" onClick={() => nav('/onboarding/goal')}>
            Back
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? 'Saving…' : 'Agree and continue'}
          </button>
        </div>
      </form>
    </section>
  );
}
