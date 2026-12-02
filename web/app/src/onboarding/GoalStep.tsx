import { useNavigate } from 'react-router';
import { RadioCards, Steps } from '../components/ui';
import { useOnboarding } from './OnboardingContext';
import { ACCENTS, GOALS, type Goal } from './options';
import { useT } from '../i18n/useT';
import { useResumeGuard } from './useResume';

export function GoalStep() {
  const { draft, update } = useOnboarding();
  const { t } = useT();
  const nav = useNavigate();
  const lost = useResumeGuard('/onboarding/goal');
  if (lost) return null;
  return (
    <section aria-labelledby="goal-h">
      <Steps current={2} total={4} />
      <h1 id="goal-h">{t('onboarding.goal.title')}</h1>
      <RadioCards<Goal>
        legend={t('onboarding.goal.legend')}
        legendHidden
        name="goal"
        options={GOALS.map((g) => ({ value: g.value, label: g.label }))}
        value={draft.goal}
        onChange={(goal) => update({ goal })}
      />
      <h2 id="accent-h">{t('onboarding.accent.title')}</h2>
      <RadioCards
        legend={t('onboarding.accent.legend')}
        legendHidden
        name="accent"
        options={ACCENTS.map((a) => ({ value: a.value, label: a.label }))}
        value={draft.accent}
        onChange={(accent) => update({ accent })}
      />
      <p className="muted">{t('onboarding.accent.note')}</p>
      <div className="actions">
        <button type="button" className="btn" onClick={() => nav('/onboarding/language')}>
          {t('common.back')}
        </button>
        <button type="button" className="btn primary" onClick={() => nav('/onboarding/consent')}>
          {t('common.continue')}
        </button>
      </div>
      <p className="muted">{t('onboarding.goal.skipNote')}</p>
    </section>
  );
}
