import { useEffect, useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { toApiError } from '../api/client';
import type { Session, SessionSummary, Streak } from '../api/types';
import { FocusNotFound, isMissing } from '../components/FocusNotFound';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { skillName } from '../i18n/skillName';
import { progressApi, sessionApi } from './api';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { Icon } from '../components/Icon';
import { usePageTitleKey } from '../components/RouteA11y';
import { coursesApi } from '../courses/api';
import { courseTitle, humaniseId } from '../courses/courseText';
import { LessonComplete } from '../courses/LessonComplete';
import { useStartLesson } from '../courses/useStartLesson';
import { StreakFlame } from '../streak/StreakFlame';
import { localDay, streakIncreased, writeSeen } from '../streak/streakSeen';
import { timezone } from './api';

export function formatDuration(s: number): string {
  const m = Math.floor(s / 60);
  const r = s % 60;
  if (m === 0) return t('summary.duration.s', { s: r });
  return r ? t('summary.duration.ms', { m, s: r }) : t('summary.duration.m', { m });
}

/**
 * A lesson that ended with no spoken take scored above 0: it is not marked done, nothing counts
 * toward the streak, and the learner is offered the lesson again. (A lesson stopped early with a
 * real score is still an ordinary summary.)
 */
export function nothingSaved(summary: SessionSummary): boolean {
  const l = summary.lesson;
  return !!l && !l.completed && !(l.score_0_100 && l.score_0_100 > 0);
}

/**
 * The session was left before it ran its course: a lesson that is not complete, or a session that
 * stopped before its item target and before its time was up (or was replaced by another one).
 * It gets an honest "You stopped early" summary: no gains, no "well done".
 */
export function stoppedEarly(summary: SessionSummary, session: Pick<Session, 'status' | 'target_items' | 'time_budget_s'> | null): boolean {
  if (summary.lesson) return !summary.lesson.completed;
  if (!session) return false;
  if (session.status === 'abandoned') return true;
  return summary.items_completed < session.target_items && summary.duration_s < session.time_budget_s;
}

const pct = (p: number) => Math.round(p * 100);

export function SummaryView({
  summary,
  streak,
  covered = false,
  onNextLesson,
  streakPlayed = false,
  nextLabel,
  onRetryLesson,
  early = false,
}: {
  summary: SessionSummary;
  streak: Streak | null;
  /** The lesson-complete moment is on top: keep this inert and without its own actions. */
  covered?: boolean;
  /** A completed lesson with a next one: "Next lesson" is the primary action here too. */
  onNextLesson?: (() => void) | null;
  /** The streak fire already played on the lesson-complete moment. */
  streakPlayed?: boolean;
  nextLabel?: string;
  /** A lesson where nothing could be scored: "Try this lesson again". */
  onRetryLesson?: (() => void) | null;
  /** Left before the end (see `stoppedEarly`): say so, with no gain or praise. */
  early?: boolean;
}) {
  useT();
  const h1 = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (!covered) h1.current?.focus();
  }, [covered]);
  const isLesson = !!summary.lesson;
  if (nothingSaved(summary)) {
    return (
      <section aria-labelledby="sum-h" inert={covered} aria-hidden={covered || undefined} data-testid="nothing-saved">
        <h1 id="sum-h" ref={h1} tabIndex={-1}>
          {t('summary.nothingSaved.title')}
        </h1>
        <p className="lead">{t('summary.nothingSaved.lead')}</p>
        {covered ? null : (
          <div className="actions">
            <Link className="btn" to="/today">
              {t('lesson.complete.today')}
            </Link>
            {onRetryLesson ? (
              <button type="button" className="btn primary" onClick={onRetryLesson}>
                {t('summary.nothingSaved.retry')}
              </button>
            ) : null}
          </div>
        )}
      </section>
    );
  }
  // A lesson shows its own score everywhere (the lesson-complete card says the same number).
  const averageScore = summary.lesson?.score_0_100 ?? summary.average_overall_0_100;
  const change = summary.streak ?? null;
  const celebrate = !early && !covered && !streakPlayed && streakIncreased(change);
  const days = change?.after_days ?? streak?.current_days ?? null;
  const gains = summary.mastery_changes.filter((c) => c.p_after > c.p_before);
  // Peak-end rule (P5-UX-6): end on the single biggest step, named in one sentence.
  const peak = gains.reduce<(typeof gains)[number] | null>((best, c) => (!best || c.p_after - c.p_before > best.p_after - best.p_before ? c : best), null);
  const peakPoints = peak ? pct(peak.p_after) - pct(peak.p_before) : 0;
  return (
    <section aria-labelledby="sum-h" inert={covered} aria-hidden={covered || undefined}>
      <h1 id="sum-h" ref={h1} tabIndex={-1}>
        {early ? t('summary.stopped.title') : summary.items_completed > 0 ? t(isLesson ? 'summary.title.lessonDone' : 'summary.title.done') : t('summary.title.ended')}
      </h1>
      <p className="lead">
        {early
          ? t('summary.stopped.lead', { count: summary.items_completed })
          : summary.items_completed > 0
            ? gains.length
              ? t('summary.lead.gains', { count: gains.length })
              : t('summary.lead.noGains')
            : t('summary.lead.none')}
      </p>
      {!early && peak && peakPoints > 0 ? (
        <p className="peak card">
          <Icon name="trend-up" /> <span>{t('summary.peak', { skill: skillName(peak.skill_id), points: peakPoints })}</span>
        </p>
      ) : null}
      <dl className="stat-tiles">
        <div className="card">
          <dt>{t('summary.takes')}</dt>
          <dd>{summary.items_completed}</dd>
        </div>
        <div className="card">
          <dt>{t('summary.time')}</dt>
          <dd>{formatDuration(summary.duration_s)}</dd>
        </div>
        <div className="card">
          <dt>{t('summary.average')}</dt>
          <dd>{averageScore ?? '–'}</dd>
        </div>
        {days !== null ? (
          <div className="card">
            <dt>{t('summary.streak')}</dt>
            <dd className="streak-tile">
              <StreakFlame days={days} from={change?.before_days} celebrate={celebrate} showNumber={false} size="sm" />
              <span>{t('summary.days', { count: days })}</span>
            </dd>
          </div>
        ) : null}
      </dl>
      {summary.mastery_changes.length ? (
        <>
          <h2>{t('summary.changed')}</h2>
          <ul className="stack" style={{ listStyle: 'none', padding: 0 }} aria-label={t('summary.changesLabel')}>
            {summary.mastery_changes.map((c) => {
              const d = pct(c.p_after) - pct(c.p_before);
              const word = d > 0 ? t('summary.up') : d < 0 ? t('summary.down') : t('summary.noChange');
              return (
                <li key={c.skill_id} className="card row spread">
                  <strong>{skillName(c.skill_id)}</strong>
                  <span>
                    {pct(c.p_before)}% → {pct(c.p_after)}%{' '}
                    <span className={`badge ${d > 0 ? 'v-good' : 'v-unsure'}`}>
                      <Icon name={d > 0 ? 'trend-up' : d < 0 ? 'trend-down' : 'trend-flat'} /> {word}
                      {d !== 0 ? ` ${Math.abs(d)}` : ''}
                    </span>
                  </span>
                </li>
              );
            })}
          </ul>
        </>
      ) : null}
      {covered ? null : onNextLesson ? (
        <div className="actions">
          <Link className="btn" to="/today">
            {t('lesson.complete.today')}
          </Link>
          <button type="button" className="btn primary" onClick={onNextLesson}>
            {nextLabel || t('lesson.complete.next')}
          </button>
        </div>
      ) : (
        <div className="actions">
          <Link className="btn" to="/today">
            {t('summary.doneToday')}
          </Link>
          <Link className="btn primary" to="/progress">
            {t('today.link.progress')}
          </Link>
        </div>
      )}
    </section>
  );
}

/**
 * Loading the summary is read-only: GET the session first (an unknown or malformed id is "not
 * found", and a session that is still active goes back to the session). Only then POST end, which
 * for a session that already ended just returns the stored summary. Ending happens from the
 * leave action, never from here.
 */
export function SessionSummaryPage() {
  const { sessionId = '' } = useParams();
  const nav = useNavigate();
  const [summary, setSummary] = useState<SessionSummary | null>(null);
  const [session, setSession] = useState<Session | null>(null);
  const [streak, setStreak] = useState<Streak | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [missing, setMissing] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cancelled = false;
    sessionApi
      .get(sessionId)
      .then(async (s) => {
        if (cancelled) return;
        if (s.status === 'active') {
          nav(`/session/${sessionId}`, { replace: true });
          return;
        }
        const sum = await sessionApi.end(sessionId);
        if (cancelled) return;
        setSession(s);
        setSummary(sum);
      })
      .catch((e) => {
        if (cancelled) return;
        const err = toApiError(e);
        if (isMissing(err)) setMissing(true);
        else setError(err.code);
      });
    progressApi
      .summary()
      .then((p) => !cancelled && setStreak(p.streak))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [sessionId, attempt, nav]);

  if (missing) return <FocusNotFound title={t('session.notFound.title')} linkLabel={t('session.notFound.link')} to="/today" />;
  if (error)
    return (
      <ErrorNotice
        code={error}
        onRetry={() => {
          setError(null);
          setAttempt((n) => n + 1);
        }}
      />
    );
  if (!summary) return <PageSkeleton label={t('summary.loading')} />;
  return <SummaryWithLesson summary={summary} streak={streak} early={stoppedEarly(summary, session)} />;
}

/** A completed lesson opens on the lesson-complete moment; "See the details" shows the summary. */
function SummaryWithLesson({ summary, streak, early }: { summary: SessionSummary; streak: Streak | null; early: boolean }) {
  const nav = useNavigate();
  usePageTitleKey(summary.lesson ? 'title.lessonSummary' : null);
  const outcome = summary.lesson?.completed ? summary.lesson : null;
  const [open, setOpen] = useState(!!outcome);
  const [course, setCourse] = useState<{ title: string; index: number | null; lessons?: number; minutes?: number } | null>(null);
  const next = useStartLesson();
  const courseId = outcome?.course_id ?? null;
  const lessonId = outcome?.lesson_id ?? null;
  // The course is finished: offer the next one (LessonOutcome.next_course_id).
  const nextCourseId = outcome && !outcome.next_lesson_id ? outcome.next_course_id : null;
  const [nextCourse, setNextCourse] = useState<{ title: string; lessonId: string } | null>(null);
  useEffect(() => {
    if (!nextCourseId) return;
    let cancelled = false;
    coursesApi
      .get(nextCourseId)
      .then((c) => !cancelled && c.next_lesson_id && setNextCourse({ title: courseTitle(c), lessonId: c.next_lesson_id }))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [nextCourseId]);

  useEffect(() => {
    if (!courseId) return;
    let cancelled = false;
    coursesApi
      .get(courseId)
      .then((c) => {
        if (cancelled) return;
        const l = c.lessons.find((x) => x.id === lessonId);
        setCourse({ title: courseTitle(c), index: l?.order ?? null, lessons: c.lesson_count, minutes: c.estimated_minutes });
      })
      .catch(() => !cancelled && setCourse({ title: humaniseId(courseId), index: null }));
    return () => {
      cancelled = true;
    };
  }, [courseId, lessonId]);

  // The streak shown here counts as seen, so Today does not celebrate the same day again.
  const after = summary.streak?.after_days;
  const increased = streakIncreased(summary.streak);
  useEffect(() => {
    if (increased && after !== undefined) writeSeen({ days: after, date: localDay(new Date(), timezone()) });
  }, [increased, after]);

  const onNext = outcome?.next_lesson_id
    ? () => void next.start(outcome.next_lesson_id!, { courseTitle: course?.title || undefined, transition: true })
    : nextCourse
      ? () => void next.start(nextCourse.lessonId, { courseTitle: nextCourse.title, transition: true })
      : null;
  const nextLabel = outcome?.next_lesson_id ? t('lesson.complete.next') : nextCourse ? t('lesson.complete.nextCourse', { course: nextCourse.title }) : '';
  // While the moment is open, nothing else is on the page: the details render once asked for.
  return (
    <>
      {open && outcome ? null : (
        <SummaryView
          summary={summary}
          streak={streak}
          onNextLesson={outcome ? onNext : null}
          nextLabel={nextLabel}
          streakPlayed={!!outcome}
          early={early}
          onRetryLesson={summary.lesson ? () => void next.start(summary.lesson!.lesson_id) : null}
        />
      )}
      {open && outcome && course ? (
        <LessonComplete
          outcome={outcome}
          streak={summary.streak}
          courseName={course.title}
          lessonIndex={course.index}
          recordings={summary.items_completed}
          totals={course.lessons ? { lessons: course.lessons, minutes: course.minutes ?? 0 } : null}
          onNext={onNext}
          nextLabel={nextLabel}
          nextBusy={next.busy !== null}
          onToday={() => nav('/today')}
          onDetails={() => setOpen(false)}
        />
      ) : null}
      {next.error ? <ErrorNotice code={next.error} onRetry={() => onNext?.()} /> : null}
    </>
  );
}
