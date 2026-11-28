import { useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import { ErrorNotice } from '../components/ui';
import { isOnboarded, useAuth } from './AuthContext';
import { GoogleButton } from './GoogleButton';
import { useT } from '../i18n/useT';

export function LogIn() {
  const { login } = useAuth();
  const { t } = useT();
  const nav = useNavigate();
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; detail: string | null } | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const me = await login(email.trim(), password);
      nav(isOnboarded(me) ? '/today' : '/onboarding/language', { replace: true });
    } catch (err) {
      const a = toApiError(err);
      setError({ code: a.code, detail: a.code === 'invalid_credentials' ? null : (a.problem?.detail ?? null) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-labelledby="li-h">
      <h1 id="li-h">{t('auth.login.title')}</h1>
      <p className="lead">{t('auth.login.lead')}</p>
      <GoogleButton />
      {error ? <ErrorNotice code={error.code} detail={error.detail} /> : null}
      <form onSubmit={submit}>
        <div className="field">
          <label htmlFor="li-email">{t('auth.field.email')}</label>
          <input id="li-email" type="email" autoComplete="email" value={email} onChange={(e) => setEmail(e.target.value)} required />
        </div>
        <div className="field">
          <label htmlFor="li-password">{t('auth.field.password')}</label>
          <input
            id="li-password"
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
          />
        </div>
        <button type="submit" className="btn primary" style={{ width: '100%' }} disabled={busy}>
          {busy ? t('auth.login.busy') : t('auth.login.submit')}
        </button>
      </form>
      <p className="muted center" style={{ marginTop: 24 }}>
        {t('auth.login.newHere')} <Link to="/signup">{t('auth.login.createAccount')}</Link>
      </p>
    </section>
  );
}
