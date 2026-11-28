import { useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import { ErrorNotice } from '../components/ui';
import { isOnboarded, useAuth } from './AuthContext';
import { GoogleButton } from './GoogleButton';

export function LogIn() {
  const { login } = useAuth();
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
      nav(isOnboarded(me) ? '/practice' : '/onboarding/language', { replace: true });
    } catch (err) {
      const a = toApiError(err);
      setError({ code: a.code, detail: a.code === 'invalid_credentials' ? null : (a.problem?.detail ?? null) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-labelledby="li-h">
      <h1 id="li-h">Welcome back</h1>
      <p className="lead">Log in to keep practising.</p>
      <GoogleButton />
      {error ? <ErrorNotice code={error.code} detail={error.detail} /> : null}
      <form onSubmit={submit}>
        <div className="field">
          <label htmlFor="li-email">Email</label>
          <input id="li-email" type="email" autoComplete="email" value={email} onChange={(e) => setEmail(e.target.value)} required />
        </div>
        <div className="field">
          <label htmlFor="li-password">Password</label>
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
          {busy ? 'Logging in…' : 'Log in'}
        </button>
      </form>
      <p className="muted center" style={{ marginTop: 24 }}>
        New here? <Link to="/signup">Create an account</Link>
      </p>
    </section>
  );
}
