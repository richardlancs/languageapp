import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { Accent, PlacementResult, PlacementStep } from '../api/types';
import { useRealtime } from '../attempts/realtime';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, Spinner } from '../components/ui';
import { Prompt } from '../practice/Drill';
import { skillLabel } from '../practice/kinds';
import { TakeRecorder } from '../practice/TakeRecorder';
import { placementApi, sessionApi } from './api';
import { ProgressBar, WhyChip } from './parts';

const STORE_KEY = 'cs_placement_id';
const store = {
  get: () => {
    try {
      return sessionStorage.getItem(STORE_KEY);
    } catch {
      return null;
    }
  },
  set: (id: string | null) => {
    try {
      if (id) sessionStorage.setItem(STORE_KEY, id);
      else sessionStorage.removeItem(STORE_KEY);
    } catch {
      // storage blocked: resuming just won't be offered
    }
  },
};

type Phase =
  | { k: 'intro'; resumeId: string | null }
  | { k: 'loading' }
  | { k: 'step'; step: PlacementStep; note: string | null; key: number }
  | { k: 'done'; result: PlacementResult }
  | { k: 'error'; code: string; retryId: string | null };

export function PlacementResultView({ result, onStart, starting }: { result: PlacementResult; onStart: () => void; starting: boolean }) {
  const h1 = useRef<HTMLHeadingElement>(null);
  useEffect(() => h1.current?.focus(), []);
  return (
    <section aria-labelledby="pr-h">
      <h1 id="pr-h" ref={h1} tabIndex={-1}>
        Your top {result.focus_skills.length} focus sounds
      </h1>
      <p className="lead">These will make the biggest difference to how clearly you are understood. Your sessions will start with them.</p>
      <ol className="focus-list" aria-label="Focus sounds, most important first">
        {result.focus_skills.map((s, i) => (
          <li key={s} className="card">
            <span className="focus-rank" aria-hidden="true">
              {i + 1}
            </span>
            <strong lang="en">{skillLabel(s)}</strong>
          </li>
        ))}
      </ol>
      {result.level_estimate ? (
        <p>
          Level estimate: <strong>{result.level_estimate}</strong>
          <span className="muted"> · from {result.items_answered} short recordings</span>
        </p>
      ) : null}
      <div className="actions">
        <Link className="btn" to="/progress">
          See your progress
        </Link>
        <button type="button" className="btn primary" onClick={onStart} disabled={starting}>
          {starting ? 'Starting…' : "Start today's session"}
        </button>
      </div>
    </section>
  );
}

/** About 3 minutes: the engine serves 12-20 items adaptively; each scored take is submitted as an answer. */
export function Placement() {
  const nav = useNavigate();
  const { me } = useAuth();
  const [accent, setAccent] = useState<Accent>(me?.target_accent ?? 'us');
  const [phase, setPhase] = useState<Phase>(() => ({ k: 'intro', resumeId: store.get() }));
  const [starting, setStarting] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);
  const realtime = useRealtime();
  const keyRef = useRef(0);

  const show = useCallback((step: PlacementStep, note: string | null = null) => {
    if (step.status === 'done' && step.result) {
      store.set(null);
      setPhase({ k: 'done', result: step.result });
    } else {
      store.set(step.placement_id);
      setPhase({ k: 'step', step, note, key: ++keyRef.current });
    }
  }, []);

  const begin = useCallback(
    async (resumeId: string | null) => {
      setPhase({ k: 'loading' });
      try {
        let step: PlacementStep | null = null;
        if (resumeId) {
          step = await placementApi.get(resumeId).catch((e: unknown) => {
            // Gone (abandoned or another account): start a fresh one.
            if (toApiError(e).status === 404) return null;
            throw e;
          });
        }
        show(step ?? (await placementApi.start()));
      } catch (e) {
        setPhase({ k: 'error', code: toApiError(e).code, retryId: resumeId });
      }
    },
    [show],
  );

  const onScored = useCallback(
    async (attemptId: string) => {
      if (phase.k !== 'step') return;
      const id = phase.step.placement_id;
      try {
        show(await placementApi.answer(id, attemptId), 'Got it.');
      } catch (e) {
        const err = toApiError(e);
        if (err.code === 'invalid_state') show(await placementApi.get(id).catch(() => phase.step), "Let's record that one again.");
        else setPhase({ k: 'error', code: err.code, retryId: id });
      }
    },
    [phase, show],
  );

  async function startSession() {
    setStarting(true);
    setStartError(null);
    try {
      const s = await sessionApi.start();
      nav(`/session/${s.session_id}`);
    } catch (e) {
      setStartError(toApiError(e).code);
      setStarting(false);
    }
  }

  if (phase.k === 'error') {
    const id = phase.retryId;
    return <ErrorNotice code={phase.code} onRetry={() => void begin(id)} />;
  }
  if (phase.k === 'loading') return <Spinner label="Getting the next one ready…" />;
  if (phase.k === 'done')
    return (
      <>
        <PlacementResultView result={phase.result} onStart={() => void startSession()} starting={starting} />
        {startError ? <ErrorNotice code={startError} onRetry={() => void startSession()} /> : null}
      </>
    );
  if (phase.k === 'intro')
    return (
      <section aria-labelledby="pl-intro">
        <h1 id="pl-intro">Find your focus sounds</h1>
        <p className="lead">About 3 minutes. Say a few short words and sentences, and we&apos;ll find the 3 sounds that will help you most.</p>
        <ul>
          <li>There&apos;s no pass or fail. Just speak the way you normally do.</li>
          <li>Each recording takes a few seconds. It gets easier or harder as you go.</li>
        </ul>
        <div className="actions">
          <Link className="btn" to="/today">
            Not now
          </Link>
          {phase.resumeId ? (
            <button type="button" className="btn" onClick={() => void begin(phase.resumeId)}>
              Continue where I left off
            </button>
          ) : null}
          <button type="button" className="btn primary" onClick={() => void begin(null)}>
            Start
          </button>
        </div>
      </section>
    );

  const { step } = phase;
  const item = step.item;
  if (!item || !step.choice) return <Spinner label="Getting the next one ready…" />;
  const text = `${step.items_answered + 1} · up to ${step.max_items}`;
  return (
    <section aria-labelledby="placement-prompt">
      <div className="session-head">
        <div className="session-progress">
          <p className="muted" style={{ margin: 0 }} data-testid="placement-progress">
            Finding your focus sounds · {text}
          </p>
          <ProgressBar value={step.items_answered / step.max_items} label="Placement progress" text={`Recording ${text}`} />
        </div>
        <Link className="btn small" to="/today">
          Stop for now
        </Link>
      </div>
      <WhyChip choice={step.choice} />
      <div role="status" className="center muted" style={{ minHeight: '1.5em' }}>
        {phase.note}
      </div>
      <Prompt item={item} accent={accent} onAccent={setAccent} headingId="placement-prompt" focusOnMount />
      <TakeRecorder key={phase.key} item={item} sessionId={step.placement_id} realtime={realtime} onScored={(id) => void onScored(id)} />
    </section>
  );
}
