import { useId, useState } from 'react';
import { Switch } from '../components/ui';
import { getLocale } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import onboarding from '../onboarding/Onboarding.module.css';
import styles from './Reminders.module.css';
import { changeTime, disableReminders, enableReminders, loadPrefs, pushSupported, type EnableResult } from './reminders';

/** Opt-in review reminders: permission, device registration (interface 3) and a local time. */
export function ReminderSettings() {
  const { t } = useT();
  const timeId = useId();
  const [prefs, setPrefs] = useState(loadPrefs);
  const [time, setTime] = useState(prefs?.time ?? '19:00');
  const [msg, setMsg] = useState<EnableResult | 'saved' | null>(null);
  const [busy, setBusy] = useState(false);
  const on = !!prefs;

  async function run(fn: () => Promise<EnableResult>) {
    setBusy(true);
    const r = await fn();
    setMsg(r === 'ok' ? 'saved' : r);
    setPrefs(loadPrefs());
    setBusy(false);
  }

  if (!pushSupported()) return <p className="muted">{t('reminders.unsupported')}</p>;
  return (
    <div className={`stack ${onboarding.switches}`} data-testid="reminders">
      <Switch
        checked={on}
        onChange={(v) => !busy && void (v ? run(() => enableReminders(time, getLocale())) : disableReminders().then(() => (setPrefs(loadPrefs()), setMsg(null))))}
        label={t('reminders.toggle')}
        description={t('reminders.lead')}
      />
      <div className={`row ${styles.row}`}>
        <label htmlFor={timeId}>{t('reminders.time')}</label>
        <input
          id={timeId}
          type="time"
          className={styles.time}
          autoComplete="off"
          value={time}
          onChange={(e) => setTime(e.target.value)}
          onBlur={() => on && !busy && time !== prefs?.time && void run(() => changeTime(time, getLocale()))}
        />
      </div>
      <p role="status" className="muted">
        {msg ? t(`reminders.msg.${msg}`) : ''}
      </p>
    </div>
  );
}
