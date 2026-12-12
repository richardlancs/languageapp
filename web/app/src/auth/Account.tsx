import { useEffect, useId, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { ConsentType } from '../api/types';
import { Icon } from '../components/Icon';
import { ErrorNotice, Switch } from '../components/ui';
import { config } from '../config';
import { CONSENTS, l1Display } from '../onboarding/options';
import onboarding from '../onboarding/Onboarding.module.css';
import styles from './Account.module.css';
import { useAuth } from './AuthContext';
import { ReminderSettings } from '../reminders/ReminderSettings';
import { StreakSetting } from '../streak/StreakSetting';
import { StrictnessPicker } from '../results/StrictnessPicker';
import { isStrictness, markStrictnessSynced, pendingStrictnessMigration, saveStrictness } from '../results/strictness';
import { LocaleSwitcher } from '../i18n/LocaleSwitcher';
import { useT } from '../i18n/useT';
import { ThemePicker } from '../theme/ThemePicker';

// Plan, reports and data pages: one navigation list, each row a title, a one-line summary and a chevron.
const MORE_LINKS = [
  { to: '/offline', title: 'offline.link', desc: 'account.offlineDesc' },
  { to: '/account/billing', title: 'account.billingLink', desc: 'account.billingDesc' },
  { to: '/pricing', title: 'account.pricingLink', desc: 'account.pricingDesc' },
  { to: '/reports', title: 'account.reportsLink', desc: 'account.reportsDesc' },
  { to: '/account/privacy', title: 'account.privacyLink', desc: 'account.privacyDesc' },
] as const;

/** Sections, in page order: the local index on wide screens and the anchors the command palette opens. */
const SECTIONS = [
  { id: 'profile', label: 'account.section.profile' },
  { id: 'language', label: 'locale.label' },
  { id: 'theme', label: 'account.theme.title' },
  { id: 'feedback', label: 'strictness.title' },
  { id: 'reminders', label: 'reminders.title' },
  { id: 'choices', label: 'account.choices' },
  { id: 'more', label: 'account.more' },
] as const;

/** Opens /account#section at that section (the router does not scroll to a hash by itself). */
function useHashTarget(ready: boolean) {
  const { hash } = useLocation();
  useEffect(() => {
    if (!ready || !hash) return;
    const el = document.getElementById(hash.slice(1));
    if (!el) return;
    el.scrollIntoView({ block: 'start' });
    el.querySelector<HTMLElement>('h2')?.focus({ preventScroll: true });
  }, [hash, ready]);
}

export function Account() {
  const { me, updateMe, logout } = useAuth();
  useHashTarget(!!me);
  const nav = useNavigate();
  const { t } = useT();
  const uid = useId();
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

  const h2 = (id: string, key: string) => (
    <h2 id={`acc-${id}-h`} tabIndex={-1}>
      {t(key)}
    </h2>
  );

  return (
    <section aria-labelledby="acc-h" className={styles.page}>
      <h1 id="acc-h">{t('account.title')}</h1>
      <div className={styles.layout}>
        <nav className={styles.index} aria-label={t('account.section.label')}>
          <ul>
            {SECTIONS.map((sec) => (
              <li key={sec.id}>
                <a href={`#${sec.id}`}>{t(sec.label)}</a>
              </li>
            ))}
          </ul>
        </nav>
        <div className={styles.body}>
          <section id="profile" aria-labelledby="acc-profile-h" className={styles.group}>
            <h2 id="acc-profile-h" className="visually-hidden" tabIndex={-1}>
              {t('account.section.profile')}
            </h2>
            <div className="card">
              <dl className={styles.profile}>
                <dt className="muted">{t('account.email')}</dt>
                <dd>{me.email}</dd>
                <dt className="muted">{t('account.l1')}</dt>
                <dd>{l1Name}</dd>
                <dt className="muted">{t('account.accent')}</dt>
                <dd>{me.target_accent === 'uk' ? t('account.accentUk') : t('account.accentUs')}</dd>
                <dt className="muted">{t('account.plan')}</dt>
                <dd>{t(`billing.plan.${me.plan_id ?? 'free'}`)}</dd>
              </dl>
            </div>
          </section>
          <section id="language" aria-labelledby="acc-language-h" className={styles.group}>
            {h2('language', 'locale.label')}
            <div className="card">
              <LocaleSwitcher />
            </div>
          </section>
          <section id="theme" aria-labelledby="acc-theme-h" className={styles.group}>
            {h2('theme', 'account.theme.title')}
            <div className="card">
              <ThemePicker />
            </div>
          </section>
          <section id="feedback" aria-labelledby="acc-feedback-h" className={styles.group}>
            {h2('feedback', 'strictness.title')}
            <div className={`card ${styles.strict}`}>
              <StrictnessPicker value={serverStrictness} onSave={(s) => updateMe({ scoring_strictness: s })} />
            </div>
          </section>
          <section id="reminders" aria-labelledby="acc-reminders-h" className={styles.group}>
            {h2('reminders', 'reminders.title')}
            <ReminderSettings />
            <StreakSetting />
          </section>
          <section id="choices" aria-labelledby="acc-choices-h" className={styles.group}>
            {h2('choices', 'account.choices')}
            <p className="muted">{t('account.choicesHint')}</p>
            {/* One settings list: the Switch rows lose their own card here (Account.module.css), so the
                onboarding flow, which shares Switch and the .switches track styles, is unchanged. */}
            <div role="group" aria-labelledby="acc-choices-h" className={`card ${styles.settingsList} ${onboarding.switches}`}>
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
          </section>
          <section id="more" aria-labelledby="acc-more-h" className={styles.group}>
            {h2('more', 'account.more')}
            <nav aria-labelledby="acc-more-h" className={`card ${styles.navCard}`}>
              <ul className={styles.navList}>
                {MORE_LINKS.map((l, i) => (
                  <li key={l.to}>
                    <Link to={l.to} className={styles.navRow} aria-describedby={`${uid}-d${i}`}>
                      <span className={styles.navText}>
                        <span className={styles.navTitle}>{t(l.title)}</span>
                        {/* The name is the title, from the content, so it matches the visible label (WCAG 2.5.3;
                            aria-labelledby made axe report label-content-name-mismatch). The line below is
                            the description: hidden from the name, still read through aria-describedby. */}
                        <span className={styles.navDesc} id={`${uid}-d${i}`} aria-hidden="true">
                          {t(l.desc)}
                        </span>
                      </span>
                      <Icon name="chevron" className={styles.chevron} />
                    </Link>
                  </li>
                ))}
              </ul>
            </nav>
          </section>
          <div className={styles.actions}>
            <div className={styles.utility}>
              <Link className="btn" to="/onboarding/mic">
                {t('account.checkMic')}
              </Link>
              <Link className="btn" to="/placement">
                {t('placement.retake')}
              </Link>
            </div>
            <button type="button" className={`btn ${styles.logout}`} onClick={signOut}>
              {t('account.logOut')}
            </button>
          </div>
        </div>
      </div>
    </section>
  );
}
