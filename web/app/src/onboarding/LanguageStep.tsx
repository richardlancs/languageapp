import { useState } from 'react';
import { useNavigate } from 'react-router';
import { RadioCards, Steps } from '../components/ui';
import { useOnboarding } from './OnboardingContext';
import { LAUNCH_L1S, OTHER_L1S } from './options';

export function LanguageStep() {
  const { draft, update } = useOnboarding();
  const nav = useNavigate();
  const isLaunch = (c: string | null) => !!c && LAUNCH_L1S.some((l) => l.code === c);
  const [choice, setChoice] = useState<string | null>(draft.l1 ? (isLaunch(draft.l1) ? draft.l1 : 'other') : null);
  const [other, setOther] = useState<string>(draft.l1 && !isLaunch(draft.l1) ? draft.l1 : '');
  const [error, setError] = useState<string | null>(null);

  const options = [
    ...LAUNCH_L1S.map((l) => ({ value: l.code, label: l.native, sub: l.english, lang: l.lang })),
    { value: 'other', label: 'Other', sub: 'Choose from the list' },
  ];

  function next() {
    const l1 = choice === 'other' ? other : choice;
    if (!l1) {
      setError(choice === 'other' ? 'Choose your language from the list.' : 'Choose your first language to continue.');
      return;
    }
    update({ l1 });
    nav('/onboarding/goal');
  }

  return (
    <section aria-labelledby="lang-h">
      <Steps current={1} total={4} />
      <h1 id="lang-h">What&apos;s your first language?</h1>
      <p className="lead">We use it to expect the sounds that are tricky for you, and explain them in a way that makes sense.</p>
      <RadioCards legend="First language" legendHidden name="l1" options={options} value={choice} onChange={(v) => { setChoice(v); setError(null); }} />
      {choice === 'other' ? (
        <div className="field" style={{ marginTop: 16 }}>
          <label htmlFor="l1-other">Your first language</label>
          <select id="l1-other" value={other} onChange={(e) => { setOther(e.target.value); setError(null); }}>
            <option value="">Choose…</option>
            {OTHER_L1S.map((l) => (
              <option key={l.code} value={l.code}>
                {l.english}
              </option>
            ))}
          </select>
          <span className="hint">Tips for these languages are more general for now. More are coming.</span>
        </div>
      ) : null}
      <h2>App language</h2>
      <div className="card row spread">
        <span>English</span>
        <span className="muted">More languages coming soon</span>
      </div>
      {error ? (
        <p className="field-error" role="alert" style={{ color: 'var(--color-verdict-miss)' }}>
          {error}
        </p>
      ) : null}
      <div className="actions">
        <button type="button" className="btn primary" onClick={next}>
          Continue
        </button>
      </div>
    </section>
  );
}
