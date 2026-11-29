import { useCallback, useEffect, useState } from 'react';
import { useLocation, useNavigate, useParams } from 'react-router';
import { toApiError } from '../api/client';
import type { Accent, SessionNext } from '../api/types';
import { useRealtime } from '../attempts/realtime';
import type { AttemptOutcome } from '../attempts/watch';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, StatusLine } from '../components/ui';
import { Prompt } from '../practice/Drill';
import { KIND_LABEL } from '../practice/kinds';
import { TakeRecorder } from '../practice/TakeRecorder';
import { CoachText } from '../results/CoachText';
import { ProsodyPanel } from '../results/ProsodyPanel';
import { ResultsView } from '../results/ResultsView';
import { sessionApi } from './api';
import { coursesApi, type SessionLesson } from '../courses/api';
import { courseTitle } from '../courses/courseText';
import { LessonProgress } from '../courses/LessonProgress';
import type { LessonNavState } from '../courses/useStartLesson';
import { LessonWhy, secondsLeft, SessionProgress, WhyChip } from './parts';
import { hasPerceptionChoices, PerceptionCheck } from '../practice/PerceptionCheck';
import { Icon } from '../components/Icon';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';

type Ready = SessionNext & { item: NonNullable<SessionNext['item']>; choice: NonNullable<SessionNext['choice']> };
type Scored = { attemptId: string; outcome: AttemptOutcome; recording: Blob };
type Phase =
  | { k: 'loading' }
  | { k: 'item'; next: Ready; extra: boolean }
  | { k: 'result'; next: Ready; scored: Scored }
  | { k: 'ending' }
  | { k: 'error'; code: string; retry: 'finish' | 'next' | 'skip' | 'reload' };

const isReady = (n: SessionNext): n is Ready => !n.done && !!n.item && !!n.choice;

/**
 * The guided session: GET next -> record (attempt with session_id) -> results with coach and
 * prosody -> next, until the engine says done (time budget or item target), then POST end.
 */
export function SessionPage() {
  useT();
  const { sessionId = '' } = useParams();
  const nav = useNavigate();
  const { me } = useAuth();
  const [accent, setAccent] = useState<Accent>(me?.target_accent ?? 'us');
  const [phase, setPhase] = useState<Phase>({ k: 'loading' });
  const [budget, setBudget] = useState(600);
  const [clock, setClock] = useState<{ elapsed: number; at: number }>({ elapsed: 0, at: 0 });
  const [now, setNow] = useState(() => Date.now());
  const realtime = useRealtime();
  // A lesson session: known from the navigation (instant, for the view transition) or from GET.
  const navState = useLocation().state as LessonNavState | null;
  const [lesson, setLesson] = useState<SessionLesson | null>(navState?.lesson ?? null);
  const [courseName, setCourseName] = useState<string | null>(navState?.courseTitle ?? null);
  /** Items answered in this lesson; only grows, so the bar never moves back between items. */
  const [lessonDone, setLessonDone] = useState(0);

  const finish = useCallback(async () => {
    setPhase({ k: 'ending' });
    try {
      await sessionApi.end(sessionId);
      nav(`/session/${sessionId}/summary`, { replace: true });
    } catch (e) {
      setPhase({ k: 'error', code: toApiError(e).code, retry: 'finish' });
    }
  }, [sessionId, nav]);

  const apply = useCallback(
    (n: SessionNext) => {
      setClock({ elapsed: n.elapsed_s, at: Date.now() });
      setLessonDone((d) => Math.max(d, n.steps_done));
      if (isReady(n)) setPhase({ k: 'item', next: n, extra: false });
      else void finish();
    },
    [finish],
  );

  const load = useCallback(
    async (how: 'next' | 'skip' = 'next') => {
      setPhase({ k: 'loading' });
      try {
        apply(how === 'skip' ? await sessionApi.skip(sessionId) : await sessionApi.next(sessionId));
      } catch (e) {
        const err = toApiError(e);
        // Not active any more (ended elsewhere): show its summary.
        if (err.code === 'invalid_state') nav(`/session/${sessionId}/summary`, { replace: true });
        else setPhase({ k: 'error', code: err.code, retry: how });
      }
    },
    [sessionId, apply, nav],
  );

  useEffect(() => {
    let cancelled = false;
    sessionApi
      .get(sessionId)
      .then((s) => {
        if (cancelled) return;
        setBudget(s.time_budget_s);
        if (s.lesson) setLesson(s.lesson);
        if (s.status !== 'active') nav(`/session/${sessionId}/summary`, { replace: true });
        else void load();
      })
      .catch((e) => !cancelled && setPhase({ k: 'error', code: toApiError(e).code, retry: 'reload' }));
    return () => {
      cancelled = true;
    };
  }, [sessionId, load, nav]);

  const lessonCourse = lesson?.course_id ?? null;
  const lessonIndex = lesson?.index ?? null;
  /** The lesson's target skills, so the "why" line names this lesson's sound. */
  const [lessonSkills, setLessonSkills] = useState<string[] | null>(null);
  useEffect(() => {
    if (!lessonCourse) return;
    let cancelled = false;
    coursesApi
      .get(lessonCourse)
      .then((c) => {
        if (cancelled) return;
        setCourseName(courseTitle(c));
        setLessonSkills(c.lessons.find((l) => l.order === lessonIndex)?.skills ?? c.skills);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [lessonCourse, lessonIndex]);

  // Re-render the "minutes left" line now and then.
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 10_000);
    return () => window.clearInterval(timer);
  }, []);

  const onScored = useCallback(
    (attemptId: string, outcome: AttemptOutcome, recording: Blob) =>
      setPhase((p) => {
        if (p.k !== 'item') return p;
        // A scored take counts at once (an extra try of the same item does not count twice).
        if (!p.extra) setLessonDone((d) => Math.max(d, p.next.steps_done + 1));
        return { k: 'result', next: p.next, scored: { attemptId, outcome, recording } };
      }),
    [],
  );

  const left = clock.at ? secondsLeft(budget, clock.elapsed, clock.at, Math.max(now, clock.at)) : budget;
  const lessonTitle = lesson ? t('lesson.progress.title', { course: courseName ?? '', n: lesson.index, hasCourse: courseName ? 'yes' : 'no' }) : null;
  const header = (next: Ready | null) => (
    <div className={`session-head${lesson ? ' is-lesson' : ''}`}>
      {lesson ? (
        <LessonProgress
          stepsDone={phase.k === 'ending' ? lesson.item_count : lessonDone}
          step={next ? next.steps_done + 1 : undefined}
          itemCount={lesson.item_count}
          title={lessonTitle}
        />
      ) : next ? (
        <SessionProgress step={Math.min(next.steps_done + 1, next.target_items)} target={next.target_items} left={left} budget={budget} />
      ) : (
        <span />
      )}
      <button type="button" className="btn small" onClick={() => void finish()}>
        {lesson ? t('lesson.end') : t('session.end')}
      </button>
    </div>
  );

  if (phase.k === 'error') {
    const retry = phase.retry;
    const onRetry = () => {
      if (retry === 'finish') void finish();
      else if (retry === 'reload') window.location.reload();
      else void load(retry);
    };
    return <ErrorNotice code={phase.code} onRetry={onRetry} />;
  }
  if (phase.k === 'loading' || phase.k === 'ending')
    return (
      <section aria-label={t('session.label')}>
        {header(null)}
        <StatusLine label={phase.k === 'ending' ? t('session.ending') : t('session.choosing')} />
      </section>
    );

  const { next } = phase;
  if (phase.k === 'result') {
    const { scored } = phase;
    return (
      <>
        {header(next)}
        <ResultsView
          key={scored.attemptId}
          result={scored.outcome.result}
          feedback={scored.outcome.feedback}
          recording={scored.recording}
          item={next.item}
          accent={accent}
          onTryAgain={() => setPhase({ k: 'item', next, extra: true })}
          onNext={() => void load()}
          nextLabel={
            lesson && next.steps_done + 1 >= lesson.item_count ? t('lesson.finish') : !lesson && left <= 0 ? t('session.finish') : t('common.next')
          }
          coach={<CoachText attemptId={scored.attemptId} realtime={realtime} />}
          prosody={<ProsodyPanel attemptId={scored.attemptId} result={scored.outcome.result} />}
        />
      </>
    );
  }

  return (
    <section aria-labelledby="session-prompt">
      {header(next)}
      {lesson ? <LessonWhy item={next.item} skills={lessonSkills} /> : <WhyChip choice={next.choice} />}
      {hasPerceptionChoices(next.item) ? (
        <>
          <p className="muted center kind-label" style={{ margin: '16px 0 0' }}>
            <Icon name="ear" /> {t('perception.label')}
          </p>
          <PerceptionCheck key={next.item.id} item={next.item} accent={accent} onAccent={setAccent} headingId="session-prompt" onNext={() => void load('skip')} />
        </>
      ) : (
        <>
      <p className="muted center kind-label" style={{ margin: '16px 0 0' }}>
        <Icon name="mic" /> {next.item.type === 'perception' ? t('session.sayIt') : t('session.sayItKind', { kind: KIND_LABEL[next.item.type] })}
      </p>
      <Prompt item={next.item} accent={accent} onAccent={setAccent} headingId="session-prompt" focusOnMount />
      {/* An extra try of a scored item is practice only: it is not sent with the session ID. */}
      <TakeRecorder key={`${next.item.id}-${phase.extra}`} item={next.item} sessionId={phase.extra ? null : sessionId} realtime={realtime} onScored={onScored} />
      {phase.extra ? (
        <>
          <p className="muted center">{t('session.extra')}</p>
          <div className="actions">
            <button type="button" className="btn" onClick={() => void load()}>
              {t('session.goNext')}
            </button>
          </div>
        </>
      ) : (
        <div className="actions">
          <button type="button" className="btn" onClick={() => void load('skip')}>
            {t('session.skip')}
          </button>
        </div>
      )}
        </>
      )}
    </section>
  );
}
