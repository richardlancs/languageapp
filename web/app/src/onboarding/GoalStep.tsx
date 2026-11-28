import { useNavigate } from 'react-router';
import { RadioCards, Steps } from '../components/ui';
import { useOnboarding } from './OnboardingContext';
import { ACCENTS, GOALS, type Goal } from './options';

export function GoalStep() {
  const { draft, update } = useOnboarding();
  const nav = useNavigate();
  return (
    <section aria-labelledby="goal-h">
      <Steps current={2} total={4} />
      <h1 id="goal-h">What are you practising for?</h1>
      <RadioCards<Goal>
        legend="Goal"
        legendHidden
        name="goal"
        options={GOALS.map((g) => ({ value: g.value, label: g.label }))}
        value={draft.goal}
        onChange={(goal) => update({ goal })}
      />
      <h2 id="accent-h">Which accent do you want to aim for?</h2>
      <RadioCards
        legend="Target accent"
        legendHidden
        name="accent"
        options={ACCENTS.map((a) => ({ value: a.value, label: a.label }))}
        value={draft.accent}
        onChange={(accent) => update({ accent })}
      />
      <p className="muted">Both are correct English. We&apos;ll never mark you wrong for using the other one.</p>
      <div className="actions">
        <button type="button" className="btn" onClick={() => nav('/onboarding/language')}>
          Back
        </button>
        <button type="button" className="btn primary" onClick={() => nav('/onboarding/consent')}>
          Continue
        </button>
      </div>
      <p className="muted">You can skip the goal and change any of this later in Account.</p>
    </section>
  );
}
