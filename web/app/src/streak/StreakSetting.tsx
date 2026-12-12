import { Switch } from '../components/ui';
import { t } from '../i18n/i18n';
import onboarding from '../onboarding/Onboarding.module.css';
import { useShowStreak, writeShowStreak } from './streakPref';

/** Account setting: show or hide the streak on Today and Progress. */
export function StreakSetting() {
  const show = useShowStreak();
  return (
    <div className={`stack ${onboarding.switches}`} data-testid="streak-setting">
      <Switch checked={show} onChange={writeShowStreak} label={t('account.streak.toggle')} description={t('account.streak.body')} />
    </div>
  );
}
