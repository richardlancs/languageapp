import { useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { ConsentType } from '../api/types';
import { ErrorNotice, Switch } from '../components/ui';
import { config } from '../config';
import { CONSENTS, LAUNCH_L1S, OTHER_L1S } from '../onboarding/options';
import { useAuth } from './AuthContext';

export function Account() {
  const { me, updateMe, logout } = useAuth();
  const nav = useNavigate();
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState<ConsentType | null>(null);
  if (!me) return null;

  const l1Name = LAUNCH_L1S.find((l) => l.code === me.l1)?.english ?? OTHER_L1S.find((l) => l.code === me.l1)?.english ?? me.l1 ?? 'Not set';
  const granted = (t: ConsentType) => me.consents.find((c) => c.type === t)?.granted ?? false;

  async function toggle(type: ConsentType, value: boolean) {
    setSaving(type);
    setError(null);
    try {
      await updateMe({ consents: [{ type, policy_version: config.policyVersion, granted: value }] });
    } catch (e) {
      setError(toApiError(e).code);
    } finally {
      setSaving(null);
    }
  }

  async function signOut() {
    await logout();
    nav('/welcome', { replace: true });
  }

  return (
    <section aria-labelledby="acc-h">
      <h1 id="acc-h">Account</h1>
      <div className="card">
        <dl style={{ margin: 0, display: 'grid', gridTemplateColumns: 'auto 1fr', gap: '4px 16px' }}>
          <dt className="muted">Email</dt>
          <dd style={{ margin: 0 }}>{me.email}</dd>
          <dt className="muted">First language</dt>
          <dd style={{ margin: 0 }}>{l1Name}</dd>
          <dt className="muted">Target accent</dt>
          <dd style={{ margin: 0 }}>{me.target_accent === 'uk' ? 'British (UK)' : 'American (US)'}</dd>
        </dl>
      </div>
      <h2>Your choices</h2>
      <p className="muted">
        Turning off &ldquo;Process my recordings&rdquo; stops scoring until you turn it back on.
      </p>
      {CONSENTS.map((c) => (
        <Switch
          key={c.type}
          checked={granted(c.type)}
          onChange={(v) => saving === null && void toggle(c.type, v)}
          locked={c.type === 'terms_of_service' || c.type === 'privacy_policy'}
          label={c.title}
          description={c.body}
        />
      ))}
      {error ? <ErrorNotice code={error} /> : null}
      <div className="actions">
        <Link className="btn" to="/onboarding/mic">
          Check microphone
        </Link>
        <button type="button" className="btn" onClick={signOut}>
          Log out
        </button>
      </div>
    </section>
  );
}
