import { useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { ConsentType } from '../api/types';
import { ErrorNotice, Switch } from '../components/ui';
import { config } from '../config';
import { CONSENTS, l1Display } from '../onboarding/options';
import onboarding from '../onboarding/Onboarding.module.css';
import styles from './Account.module.css';
import { useAuth } from './AuthContext';
import { ReminderSettings } from '../reminders/ReminderSettings';
import { StrictnessPicker } from '../results/StrictnessPicker';
import { isStrictness, markStrictnessSynced, pendingStrictnessMigration, saveStrictness } from '../results/strictness';
import { LocaleSwitcher } from '../i18n/LocaleSwitcher';
import { useT } from '../i18n/useT';
import { ThemePicker } from '../theme/ThemePicker';

export function Account() {
  const { me, updateMe, logout } = useAuth();
  const nav = useNavigate();
  const { t } = useT();
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState<ConsentType | null>(null);
  const serverStrictness = me && isStrictness(me.scoring_strictness) ? me.scoring_strictness : undefined;

  // The profile is the source of truth: keep the offline copy in step, and send a value saved here
  // before strictness moved to the profile to the server once.
  useEffect(() => {
    if (!serverStrictness) return;
    const old = pendingStrictnessMigration(serverStrictness);
    if (!old) {
      saveStrictness(serverStrictness);
      markStrictnessSynced();
      return;
    }
    updateMe({ scoring_strictness: old }).then(markStrictnessSynced, () => undefined);
  }, [serverStrictness, updateMe]);

  if (!me) return null;

  // The first language is shown in its own script, as it was when the learner picked it.
  const l1Name = l1Display(me.l1) ?? t('account.notSet');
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
      <h1 id="acc-h">{t('account.title')}</h1>
      <div className="card">
        <dl style={{ margin: 0, display: 'grid', gridTemplateColumns: 'auto 1fr', gap: '4px 16px' }}>
          <dt className="muted">{t('account.email')}</dt>
          <dd style={{ margin: 0 }}>{me.email}</dd>
          <dt className="muted">{t('account.l1')}</dt>
          <dd style={{ margin: 0 }}>{l1Name}</dd>
          <dt className="muted">{t('account.accent')}</dt>
          <dd style={{ margin: 0 }}>{me.target_accent === 'uk' ? t('account.accentUk') : t('account.accentUs')}</dd>
          <dt className="muted">{t('account.plan')}</dt>
          <dd style={{ margin: 0 }}>{t(`billing.plan.${me.plan_id ?? 'free'}`)}</dd>
        </dl>
      </div>
      <h2>{t('locale.label')}</h2>
      <div className="card">
        <LocaleSwitcher />
      </div>
      <h2>{t('account.theme.title')}</h2>
      <div className="card">
        <ThemePicker />
      </div>
      <h2>{t('strictness.title')}</h2>
      <div className={`card ${styles.strict}`}>
        <StrictnessPicker value={serverStrictness} onSave={(s) => updateMe({ scoring_strictness: s })} />
      </div>
      <h2>{t('reminders.title')}</h2>
      <ReminderSettings />
      <h2>{t('account.more')}</h2>
      <ul className={`stack ${styles.links}`} style={{ listStyle: 'none', padding: 0, margin: 0 }}>
        <li>
          <Link to="/offline">{t('offline.link')}</Link>
        </li>
        <li>
          <Link to="/account/billing">{t('account.billingLink')}</Link>
        </li>
        <li>
          <Link to="/pricing">{t('account.pricingLink')}</Link>
        </li>
        <li>
          <Link to="/reports">{t('account.reportsLink')}</Link>
        </li>
        <li>
          <Link to="/account/privacy">{t('account.privacyLink')}</Link>
        </li>
      </ul>
      <h2>{t('account.choices')}</h2>
      <p className="muted">
        {t('account.choicesHint')}
      </p>
      <div className={onboarding.switches}>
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
      </div>
      {error ? <ErrorNotice code={error} /> : null}
      <div className="actions">
        <Link className="btn" to="/onboarding/mic">
          {t('account.checkMic')}
        </Link>
        <Link className="btn" to="/placement">
          {t('placement.retake')}
        </Link>
        <button type="button" className="btn" onClick={signOut}>
          {t('account.logOut')}
        </button>
      </div>
    </section>
  );
}
