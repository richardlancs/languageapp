import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { Accent, PlacementResult, PlacementStep } from '../api/types';
import { useRealtime } from '../attempts/realtime';
import type { AttemptOutcome } from '../attempts/watch';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { Prompt } from '../practice/Drill';
import { skillLabel } from '../practice/kinds';
import { retryKind } from '../results/verdict';
import { TakeRecorder } from '../practice/TakeRecorder';
import { placementApi, sessionApi } from './api';
import { ProgressBar, WhyChip } from './parts';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';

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
  useT();
  const h1 = useRef<HTMLHeadingElement>(null);
  useEffect(() => h1.current?.focus(), []);
  return (
    <section aria-labelledby="pr-h">
      <h1 id="pr-h" ref={h1} tabIndex={-1}>
        {t('placement.result.title', { count: result.focus_skills.length })}
      </h1>
      <p className="lead">{t('placement.result.lead')}</p>
      <ol className="focus-list" aria-label={t('placement.result.listLabel')}>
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
          {t('placement.result.level')} <strong>{result.level_estimate}</strong>
          <span className="muted"> · {t('placement.result.levelHelp', { count: result.items_answered })}</span>
        </p>
      ) : null}
      <p>{t('placement.result.next')}</p>
      <div className="actions">
        <button type="button" className="btn primary" onClick={onStart} disabled={starting}>
          {starting ? t('today.starting') : t('placement.result.start')}
        </button>
        <Link className="btn" to="/today">
          {t('placement.result.today')}
        </Link>
        <Link className="btn" to="/progress">
          {t('today.link.progress')}
        </Link>
      </div>
    </section>
  );
}

/** About 3 minutes: the engine serves 12-20 items adaptively; each scored take is submitted as an answer. */
export function Placement() {
  useT();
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
    async (attemptId: string, outcome: AttemptOutcome) => {
      if (phase.k !== 'step') return;
      const id = phase.step.placement_id;
      // Same accept rule as drills and lessons: a take that did not match the words (only part of
      // them, something else, or silence) is not an answer. Ask for it again, same item.
      if (retryKind(outcome.result)) {
        setPhase({ k: 'step', step: phase.step, note: t('placement.again'), key: ++keyRef.current });
        return;
      }
      try {
        show(await placementApi.answer(id, attemptId), t('placement.gotIt'));
      } catch (e) {
        const err = toApiError(e);
        if (err.code === 'invalid_state') show(await placementApi.get(id).catch(() => phase.step), t('placement.again'));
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
  if (phase.k === 'loading') return <PageSkeleton label={t('placement.loading')} />;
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
        <h1 id="pl-intro">{t('today.placement.title')}</h1>
        <p className="lead">{t('placement.intro.lead')}</p>
        <ul>
          <li>{t('placement.intro.noFail')}</li>
          <li>{t('placement.intro.adaptive')}</li>
        </ul>
        <div className="actions">
          <Link className="btn" to="/today">
            {t('placement.intro.notNow')}
          </Link>
          {/* An open check resumes where it left off (the server hands the same one back), so one button. */}
          <button type="button" className="btn primary" onClick={() => void begin(phase.resumeId)}>
            {phase.resumeId ? t('placement.intro.continue') : t('placement.intro.start')}
          </button>
        </div>
      </section>
    );

  const { step } = phase;
  const item = step.item;
  if (!item || !step.choice) return <PageSkeleton label={t('placement.loading')} />;
  const text = t('placement.progress.count', { n: step.items_answered + 1, max: step.max_items });
  return (
    <section aria-labelledby="placement-prompt">
      <div className="session-head">
        <div className="session-progress">
          <p className="muted" style={{ margin: 0 }} data-testid="placement-progress">
            {t('placement.progress.text', { text })}
          </p>
          <ProgressBar value={step.items_answered / step.max_items} label={t('placement.progress.label')} text={t('placement.progress.aria', { text })} />
        </div>
        <Link className="btn small" to="/today">
          {t('placement.stop')}
        </Link>
      </div>
      <WhyChip choice={step.choice} />
      <div role="status" className="center muted" style={{ minHeight: '1.5em' }}>
        {phase.note}
      </div>
      <Prompt item={item} accent={accent} onAccent={setAccent} headingId="placement-prompt" focusOnMount />
      <TakeRecorder key={phase.key} item={item} sessionId={step.placement_id} realtime={realtime} countsQuota={false} onScored={(id, outcome) => void onScored(id, outcome)} />
    </section>
  );
}
