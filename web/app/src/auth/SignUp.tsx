import { useState, type FormEvent } from 'react';
import { Link, useLocation, useNavigate } from 'react-router';
import { useOnboarding } from '../onboarding/OnboardingContext';
import { GoogleButton } from './GoogleButton';
import { useT } from '../i18n/useT';

const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

/** Step 0: account details. The account is created after the consent step (register needs L1 and consents). */
export function SignUp() {
  const { draft, update, password, setPassword } = useOnboarding();
  const { t } = useT();
  const nav = useNavigate();
  const loc = useLocation();
  const serverError = (loc.state as { error?: { field: 'email' | 'password'; message: string } } | null)?.error;
  const [email, setEmail] = useState(draft.email);
  const [name, setName] = useState(draft.displayName);
  const [pw, setPw] = useState(password);
  const [errors, setErrors] = useState<{ email?: string; password?: string }>(
    serverError ? { [serverError.field]: serverError.message } : {},
  );

  function submit(e: FormEvent) {
    e.preventDefault();
    const next: typeof errors = {};
    if (!EMAIL_RE.test(email.trim())) next.email = t('auth.signup.emailInvalid');
    if (pw.length < 12) next.password = t('auth.signup.passwordShort');
    setErrors(next);
    if (next.email || next.password) {
      document.getElementById(next.email ? 'su-email' : 'su-password')?.focus();
      return;
    }
    update({ email: email.trim(), displayName: name.trim() });
    setPassword(pw);
    nav('/onboarding/language');
  }

  return (
    <section aria-labelledby="su-h">
      <h1 id="su-h">{t('auth.signup.title')}</h1>
      <p className="lead">{t('auth.signup.lead')}</p>
      <GoogleButton />
      <form onSubmit={submit} noValidate>
        <div className="field">
          <label htmlFor="su-email">{t('auth.field.email')}</label>
          <input
            id="su-email"
            type="email"
            autoComplete="email"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            aria-invalid={errors.email ? true : undefined}
            aria-describedby={errors.email ? 'su-email-err' : undefined}
            required
          />
          {errors.email ? (
            <span className="field-error" id="su-email-err">
              {errors.email}
            </span>
          ) : null}
        </div>
        <div className="field">
          <label htmlFor="su-password">{t('auth.field.password')}</label>
          <input
            id="su-password"
            type="password"
            autoComplete="new-password"
            value={pw}
            onChange={(e) => setPw(e.target.value)}
            aria-invalid={errors.password ? true : undefined}
            aria-describedby={`su-password-hint${errors.password ? ' su-password-err' : ''}`}
            minLength={12}
            required
          />
          <span className="hint" id="su-password-hint">
            {t('auth.signup.passwordHint')}
          </span>
          {errors.password ? (
            <span className="field-error" id="su-password-err">
              {errors.password}
            </span>
          ) : null}
        </div>
        <div className="field">
          <label htmlFor="su-name">
            {t('auth.signup.nameLabel')} <span className="muted">{t('auth.signup.optional')}</span>
          </label>
          <input id="su-name" type="text" autoComplete="nickname" maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />
        </div>
        <button type="submit" className="btn primary" style={{ width: '100%' }}>
          {t('common.continue')}
        </button>
      </form>
      <p className="muted center" style={{ marginTop: 24 }}>
        {t('auth.signup.haveAccount')} <Link to="/login">{t('auth.login.submit')}</Link>
      </p>
    </section>
  );
}
