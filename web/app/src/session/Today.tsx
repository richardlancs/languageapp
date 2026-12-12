import { useEffect, useState, type ReactNode } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { Activity, ProgressSummary, RecentAttempt, SkillProgress, Streak, UiEventName, WeeklyGoal } from '../api/types';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { skillName } from '../i18n/skillName';
import { progressApi, REVIEW_BUDGET_S, SESSION_BUDGET_S, SOUND_BUDGET_S, sessionApi, timezone } from './api';
import { streakNotes } from '../progress/streakNotes';
import { lastDays } from '../progress/mastery';
import { formatDay } from '../i18n/dates';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { Icon, type IconName } from '../components/Icon';
import { coursesApi, planCourses, isNewLearner, lessonNumber, orderCourses, type CourseSummary, type PracticeWord } from '../courses/api';
import { CourseBadge, CourseMeter } from '../courses/CourseParts';
import { courseDescription, courseTitle } from '../courses/courseText';
import { useStartLesson } from '../courses/useStartLesson';
import hs from './Home.module.css';
import { WordsToPractice } from '../courses/WordsToPractice';
import { StreakFlame } from '../streak/StreakFlame';
import { localDay, readSeen, seenAfterVisit, shouldCelebrateOnToday, writeSeen } from '../streak/streakSeen';
import { FocusSoundTiles } from '../progress/FocusSoundTiles';
import { soundOutcome } from '../progress/soundOutcome';
import { goalsApi, goalText, SUGGESTED_GOAL } from '../reports/goals';
import { ProgressBar } from './parts';
import { micChecked } from '../onboarding/micChecked';
import { useShowStreak } from '../streak/streakPref';
import { track, type EventProps } from '../analytics/track';
import { useAuth } from '../auth/AuthContext';

export function streakText(s: Streak): string {
  if (s.current_days === 0) return t('today.streak.none');
  return s.practiced_today ? t('today.streak.done', { days: s.current_days }) : t('today.streak.keep', { days: s.current_days });
}

export type TodayLayout = 'new' | 'returning';

/**
 * New learner or returning. Returning as soon as any lesson is finished, or the learner has
 * practiced outside the 3-minute check (recordings without placement), or on more than one day.
 * Without course data, recordings and streak still decide, so a practiced learner never gets the welcome.
 */
export function todayLayout(
  courses: Pick<CourseSummary, 'lessons_completed'>[] | null,
  summary: Pick<ProgressSummary, 'attempts_total' | 'placement_done' | 'streak'>,
): TodayLayout {
  if (courses && !isNewLearner(courses)) return 'returning';
  const practicedBeyondCheck = summary.attempts_total > 0 && !summary.placement_done;
  return practicedBeyondCheck || summary.streak.best_days > 1 ? 'returning' : 'new';
}

/** Days with practice among the last 7 (today included), from GET /v1/progress/activity. */
export function weekDays(activity: Pick<Activity, 'days'>, now: Date, tz: string): { date: string; practiced: boolean }[] {
  const have = new Set(activity.days.filter((d) => d.attempts > 0 || d.minutes > 0).map((d) => d.date));
  return lastDays(7, now, tz).map((date) => ({ date, practiced: have.has(date) }));
}

/** Whether the flame should celebrate on this visit (the streak went up since the last one). */
function useStreakCelebration(streak: Streak) {
  const tz = timezone();
  const [today] = useState(() => localDay(new Date(), tz));
  const [play] = useState(() => shouldCelebrateOnToday(readSeen(), streak, today));
  const [from] = useState(() => readSeen()?.days);
  useEffect(() => {
    const write = seenAfterVisit(readSeen(), streak.current_days, today, play);
    if (write) writeSeen(write);
  }, [streak.current_days, today, play]);
  return { play, from: play && from !== undefined && from < streak.current_days ? from : undefined };
}

/**
 * How the learner's sounds are changing (P0-4): how many are improving, strong, or slipping, from the
 * engine's per-sound trend over many takes. Effort totals (minutes, recordings) live in the week card.
 */
function OutcomeCard({ skills, now }: { skills: SkillProgress[]; now: number }) {
  const o = soundOutcome(skills, now);
  return (
    <section className={`card ${hs.outcome}`} aria-labelledby="outcome-h" data-testid="sound-outcome">
      <h2 id="outcome-h" className={hs.sideTitle}>
        {t('home.outcome.title')}
      </h2>
      {o.measuring ? (
        <p className={hs.outcomeLine}>{t('home.outcome.measuring')}</p>
      ) : (
        <ul className={hs.outcomeList}>
          <li>
            <Icon name="trend-up" /> {t('home.outcome.improving', { count: o.improving })}
          </li>
          <li>
            <Icon name="check" /> {t('home.outcome.strong', { count: o.strong })}
          </li>
          {o.declining > 0 ? (
            <li>
              <Icon name="trend-down" /> {t('home.outcome.declining', { count: o.declining })}
            </li>
          ) : null}
        </ul>
      )}
      <p className={hs.outcomeNote}>{t('home.outcome.note')}</p>
    </section>
  );
}

/** Monday in the learner's zone: the start of a new week, a natural fresh start after a break. */
function isWeekStart(now: Date, tz: string): boolean {
  return new Intl.DateTimeFormat('en-US', { timeZone: tz, weekday: 'short' }).format(now) === 'Mon';
}

/** The streak in one quiet line: the flame (which celebrates once after it goes up) and the words. */
function StreakLine({ streak, intro }: { streak: Streak; intro?: string }) {
  const fire = useStreakCelebration(streak);
  const [now] = useState(() => new Date());
  const zero = streak.current_days === 0;
  // After a break (a streak before, none now), a fresh start instead of "no streak yet".
  const text = zero && streak.best_days > 0 ? t(isWeekStart(now, timezone()) ? 'home.week.newWeek' : 'home.week.freshStart') : zero && intro ? intro : streakText(streak);
  return (
    <p className={`streak-line ${hs.streakLine}`}>
      {zero ? null : (
        <span className={hs.statFlame}>
          <StreakFlame days={streak.current_days} from={fire.from} celebrate={fire.play} size="sm" showNumber={false} />
        </span>
      )}
      <span>{text}</span>
    </p>
  );
}

/**
 * This week (P0-3): the weekly goal first (or a one-tap suggestion), then the last 7 days with
 * minutes and recordings, then the streak once, with its forgiveness notes.
 */
function WeekCard({
  streak,
  activity,
  minutes,
  takes,
  intro,
  goal,
  onSetGoal,
}: {
  streak: Streak;
  activity: Activity | null;
  minutes: number;
  takes: number;
  intro?: string;
  /** undefined: the goal could not be loaded, so nothing is offered. */
  goal?: WeeklyGoal | null;
  onSetGoal?: () => Promise<WeeklyGoal>;
}) {
  const [current, setCurrent] = useState(goal);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const zero = streak.current_days === 0;
  const showStreak = useShowStreak();
  async function suggest() {
    if (!onSetGoal) return;
    setSaving(true);
    setError(null);
    try {
      setCurrent(await onSetGoal());
    } catch (e) {
      setError(toApiError(e).code);
    } finally {
      setSaving(false);
    }
  }
  const progressText = current ? t('goal.progressText', { progress: Math.round(current.progress), target: current.target }) : '';
  return (
    <section className="card today-streak" aria-labelledby="week-h" data-testid="week-card">
      <h2 id="week-h" className={hs.sideTitle}>
        {t('home.week.title')}
      </h2>
      {current ? (
        <div className={hs.goal} data-testid="week-goal">
          <p className={hs.goalText}>
            <span>{goalText(current)}</span>
            <span className={hs.goalCount}>{current.met ? t('home.goal.met') : progressText}</span>
          </p>
          <ProgressBar value={current.target > 0 ? current.progress / current.target : 0} label={t('goal.progressLabel')} text={progressText} />
        </div>
      ) : current === null && onSetGoal ? (
        <div className={hs.goal} data-testid="week-goal-suggest">
          <p className={hs.goalText}>{t('home.goal.none')}</p>
          <button type="button" className="btn small" onClick={() => void suggest()} disabled={saving}>
            {saving ? t('goal.saving') : t('home.goal.suggest', { days: SUGGESTED_GOAL.target })}
          </button>
          {error ? <ErrorNotice code={error} /> : null}
        </div>
      ) : null}
      {activity ? <WeekStrip activity={activity} minutes={minutes} takes={takes} /> : null}
      {showStreak ? (
        <>
          <StreakLine streak={streak} intro={intro} />
          {zero && streak.best_days === 0 ? <p className="muted streak-note">{t('home.streak.zero')}</p> : null}
          {streakNotes(streak).map((n) => (
            <p key={n} className="muted streak-note">
              {n}
            </p>
          ))}
        </>
      ) : null}
      {current ? (
        <p className={hs.goalLink}>
          <Link to="/reports">{t('goal.change')}</Link>
        </p>
      ) : null}
    </section>
  );
}

function WeekStrip({ activity, minutes, takes }: { activity: Activity; minutes: number; takes: number }) {
  const [now] = useState(() => new Date());
  const days = weekDays(activity, now, timezone());
  const count = days.filter((d) => d.practiced).length;
  return (
    <div className="week">
      <p className="week-summary">
        {t('home.week.summary', { days: count, minutes })}
        {takes > 0 ? ` · ${t('home.week.takes', { count: takes })}` : ''}
      </p>
      <ol className="week-days">
        {days.map((d, i) => (
          <li key={d.date} data-practiced={d.practiced || undefined} data-today={i === days.length - 1 || undefined}>
            <span className="week-dot" aria-hidden="true">
              {d.practiced ? <Icon name="check" /> : null}
            </span>
            <span className="week-day" aria-hidden="true">
              {formatDay(d.date, 'narrow')}
            </span>
            <span className="visually-hidden">
              {i === days.length - 1 ? t('progress.calendar.dayToday', { day: formatDay(d.date, 'long') }) : formatDay(d.date, 'long')}:{' '}
              {d.practiced ? t('progress.legend.practiced') : t('progress.calendar.none')}
            </span>
          </li>
        ))}
      </ol>
    </div>
  );
}

const STREAK_GOAL = 3;

/**
 * "Your first steps" (new learners): the account and microphone (real setup already done, credited so
 * the list starts with progress, P1-6), the check, the first lesson and a short streak. Only the next
 * step gets an action, so the hero stays the one primary.
 */
function FirstSteps({
  placementDone,
  lessonsDone,
  streakDays,
  first,
  lessonBusy,
  onStartLesson,
}: {
  placementDone: boolean;
  lessonsDone: number;
  streakDays: number;
  first: CourseSummary | null;
  lessonBusy: string | null;
  onStartLesson: (lessonId: string, course: CourseSummary) => void;
}) {
  const lessonAction = first?.next_lesson_id ? (
    <button type="button" className="link-btn" disabled={lessonBusy !== null} onClick={() => onStartLesson(first.next_lesson_id!, first)}>
      {lessonBusy === first.next_lesson_id ? t('lesson.starting') : t('home.steps.lesson.go', { course: courseTitle(first) })}
    </button>
  ) : (
    <Link to="/courses">{t('home.link.courses')}</Link>
  );
  const [mic] = useState(micChecked);
  const steps: { id: string; icon: IconName; title: string; body: string; done: boolean; action: ReactNode }[] = [
    { id: 'account', icon: 'check', title: t('home.steps.account.title'), body: t('home.steps.account.body'), done: true, action: null },
    {
      id: 'check',
      icon: 'compass',
      title: t('home.steps.check.title'),
      body: t('home.steps.check.body'),
      done: placementDone,
      // The hero card above is the check's one call to action; the list only shows where it stands.
      action: null,
    },
    {
      id: 'mic',
      icon: 'mic',
      title: t('home.steps.mic.title'),
      body: t('home.steps.mic.body'),
      done: mic,
      action: <Link to="/onboarding/mic">{t('home.steps.mic.go')}</Link>,
    },
    { id: 'lesson', icon: 'path', title: t('home.steps.lesson.title'), body: t('home.steps.lesson.body'), done: lessonsDone > 0, action: lessonAction },
    {
      id: 'streak',
      icon: 'streak',
      title: t('home.steps.streak.title', { goal: STREAK_GOAL }),
      body: t('home.steps.streak.body', { days: Math.min(streakDays, STREAK_GOAL), goal: STREAK_GOAL }),
      done: streakDays >= STREAK_GOAL,
      action: null,
    },
  ];
  const done = steps.filter((s) => s.done).length;
  const next = steps.find((s) => !s.done)?.id;
  return (
    <section className={`card ${hs.steps}`} aria-labelledby="steps-h" data-testid="first-steps">
      <div className={hs.stepsHead}>
        <h2 id="steps-h">{t('home.steps.title')}</h2>
        <p className={hs.stepsCount}>{t('home.steps.count', { done, total: steps.length })}</p>
      </div>
      <div className={`meter ${hs.stepsMeter}`} aria-hidden="true">
        <i style={{ width: `${(done / steps.length) * 100}%` }} />
      </div>
      <ol className={hs.stepList}>
        {steps.map((s, i) => {
          const state = s.done ? 'done' : s.id === next ? 'next' : 'later';
          return (
            <li key={s.id} className={hs.step} data-state={state} data-testid={`step-${s.id}`} aria-current={state === 'next' ? 'step' : undefined}>
              <span className={hs.stepMark} aria-hidden="true">
                {s.done ? <Icon name="check" /> : state === 'next' ? <Icon name={s.icon} /> : i + 1}
              </span>
              <div className={hs.stepText}>
                <p className={hs.stepTitle}>
                  {s.title}
                  <span className="visually-hidden">
                    {' '}
                    ({s.done ? t('home.steps.done') : state === 'next' ? t('home.steps.next') : t('home.steps.later')})
                  </span>
                </p>
                <p className={hs.stepBody}>{s.body}</p>
              </div>
              {state === 'next' && s.action ? <div className={hs.stepAction}>{s.action}</div> : null}
            </li>
          );
        })}
      </ol>
    </section>
  );
}

/** "Lessons for you": every open course with its progress and a one-tap start for its next lesson. */
function LessonList({
  courses,
  recommendedId,
  continueId,
  lessonBusy,
  onStartLesson,
}: {
  courses: CourseSummary[];
  /** The course Courses also shows as "Recommended next" (returning learners). */
  recommendedId?: string;
  /** The course in progress, when the coach's session is the hero instead (first row). */
  continueId?: string;
  lessonBusy: string | null;
  onStartLesson: (lessonId: string, course: CourseSummary) => void;
}) {
  if (courses.length === 0) return null;
  return (
    <section className={hs.lessons} aria-labelledby="lessons-h">
      <div className={hs.lessonsHead}>
        <h2 id="lessons-h">{t('home.lessons.title')}</h2>
        <Link to="/courses">{t('home.link.courses')}</Link>
      </div>
      <ul className={`card ${hs.lessonList}`}>
        {courses.map((c) => (
          <li key={c.id} className={hs.lesson} data-testid={c.id === continueId ? 'continue-course' : c.id === recommendedId ? 'recommended-next' : 'home-lesson'}>
            <div className={hs.lessonText}>
              {c.id === continueId ? (
                <span className="eyebrow">{t('home.back.continue')}</span>
              ) : c.id === recommendedId ? (
                <span className="eyebrow">{t('home.back.recommendedNext')}</span>
              ) : null}
              <CourseBadge course={c} />
              <Link className={hs.lessonTitle} to={`/courses/${c.id}`}>
                {courseTitle(c)}
              </Link>
              <CourseMeter course={c} label={t('courses.progressLabel', { course: courseTitle(c) })} />
            </div>
            {/* One weight per role: only the course in progress (or else the recommended one) keeps a bordered
                button; the rest are quiet, so the hero stays the one obvious start. */}
            {c.next_lesson_id ? (
              <button type="button" className={c.id === (continueId ?? recommendedId) ? 'btn small' : 'btn quiet small'} disabled={lessonBusy !== null} onClick={() => onStartLesson(c.next_lesson_id!, c)}>
                {lessonBusy === c.next_lesson_id
                  ? t('lesson.starting')
                  : t(c.lessons_completed > 0 ? 'courses.continueLesson' : 'courses.startLesson', { n: lessonNumber(c.next_lesson_id) })}
              </button>
            ) : null}
          </li>
        ))}
      </ul>
    </section>
  );
}

/**
 * "Your recent takes" (P2-10): the last read-aloud takes, each a link back to its result, with the
 * engine's verdict in words. Withheld sounds (noise) say so instead of counting as clear.
 */
function RecentTakes({ takes, onOpen }: { takes: RecentAttempt[]; onOpen?: () => void }) {
  if (takes.length === 0) return null;
  return (
    <section className={`card ${hs.recent}`} aria-labelledby="recent-h" data-testid="recent-takes">
      <h2 id="recent-h" className={hs.sideTitle}>
        {t('home.recent.title')}
      </h2>
      <ul className={hs.recentList}>
        {takes.map((a) => {
          const work = a.sounds_close + a.sounds_different;
          const verdict =
            a.sounds_judged === 0 ? t('home.recent.unjudged') : work === 0 ? t('home.recent.clear') : t('home.recent.work', { count: work });
          return (
            <li key={a.attempt_id}>
              <Link to={`/practice/${a.item_id}/result/${a.attempt_id}`} onClick={onOpen}>
                {a.text}
              </Link>
              <span className={hs.recentVerdict} data-verdict={a.sounds_judged === 0 ? 'unjudged' : work === 0 ? 'clear' : 'work'}>
                {verdict}
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

export interface TodayData {
  summary: ProgressSummary;
  /** null: the courses could not be loaded. */
  courses: CourseSummary[] | null;
  words: PracticeWord[] | null;
  activity: Activity | null;
  /** Per-sound progress for the focus tiles and the outcome line; null or absent: not loaded. */
  skills?: SkillProgress[] | null;
  /** This week's goal: null when none is set, absent when it could not be loaded. */
  goal?: WeeklyGoal | null;
  /** The latest read-aloud takes; null or absent: not loaded. */
  recent?: RecentAttempt[] | null;
}

/** A product event (sent only with analytics consent). */
export type OnEvent = (name: UiEventName, props?: EventProps) => void;

/** Of the last takes, this many noisy ones show the recording hint (dashboard plan P1-7). */
export const NOISY_HINT_MIN = 2;

/** What is starting besides the main session: a review, or a practice on one sound (its skill ID). */
export type StartingOther = 'review' | string | null;

/**
 * Today, the home page: stats across the top, the next lesson as the one primary action, every
 * other open course one tap away below it, and the week and words to practice beside them.
 * A new learner gets a welcome, the placement check first, and their first steps with progress.
 */
export function TodayView({
  data,
  onStartSession,
  starting,
  onStartLesson,
  lessonBusy,
  onStartReview,
  onPracticeSound,
  startingOther = null,
  onSetGoal,
  onEvent,
}: {
  data: TodayData;
  onStartSession: () => void;
  starting: boolean;
  onStartLesson: (lessonId: string, course: CourseSummary) => void;
  lessonBusy: string | null;
  /** Start a short review of the sounds that are due. */
  onStartReview?: () => void;
  /** Start a short practice on one focus sound. */
  onPracticeSound?: (skillId: string) => void;
  startingOther?: StartingOther;
  /** Set the suggested weekly goal; absent: no suggestion is offered. */
  onSetGoal?: () => Promise<WeeklyGoal>;
  onEvent?: OnEvent;
}) {
  const { locale } = useT();
  const { summary, courses, words, activity, skills = null, goal, recent = null } = data;
  const [now] = useState(() => Date.now());
  const anyBusy = starting || startingOther !== null || lessonBusy !== null;
  const layout = todayLayout(courses, summary);
  const minutes = Math.round(SESSION_BUDGET_S / 60);
  const ordered = courses ? orderCourses(courses) : [];
  const lessonsDone = ordered.reduce((n, c) => n + c.lessons_completed, 0);
  // A brand-new learner has nothing to show yet: no zero tiles, no empty cards, no weak sounds.
  const hasData = lessonsDone > 0 || summary.attempts_total > 0 || summary.minutes_last_7_days > 0 || summary.streak.current_days > 0;
  const textButton = (label: string, onClick: () => void, busy = false, testId?: string) => (
    <button type="button" className="link-btn" onClick={onClick} disabled={busy} data-testid={testId}>
      {label}
    </button>
  );
  const lessonButton = (c: CourseSummary, primary: boolean, label?: string) =>
    c.next_lesson_id ? (
      <button
        type="button"
        className={`btn${primary ? ' primary' : ''}`}
        disabled={lessonBusy !== null}
        onClick={() => onStartLesson(c.next_lesson_id!, c)}
        data-testid={primary ? 'today-lesson' : undefined}
      >
        {lessonBusy === c.next_lesson_id ? t('lesson.starting') : (label ?? t('courses.startLesson', { n: lessonNumber(c.next_lesson_id) }))}
      </button>
    ) : null;
  const focusNames = summary.placement_done && summary.focus_skills.length ? new Intl.ListFormat(locale, { type: 'conjunction' }).format(summary.focus_skills.map((s) => skillName(s))) : null;
  const sessionCard = (
    <div className={`card hero-card ${hs.hero}`} data-testid="today-session">
      <p className="eyebrow">{t('today.session.eyebrow')}</p>
      <h2>{t('today.session.title', { minutes })}</h2>
      <p>{t('today.session.body')}</p>
      {focusNames ? <p className="today-meta">{t('today.session.focus', { sounds: focusNames })}</p> : null}
      <div className="actions">
        <button type="button" className="btn primary" onClick={onStartSession} disabled={starting}>
          {starting ? t('today.starting') : t('today.start', { minutes })}
        </button>
      </div>
    </div>
  );
  const resume = summary.active_session_id ? (
    <p className="today-resume">
      <Link to={`/session/${summary.active_session_id}`}>{t('today.resume.button')}</Link>
    </p>
  ) : null;
  // Due reviews (P0-1): a button that starts a short review session, not a line of text.
  const review =
    summary.due_reviews > 0 ? (
      <div className={`card ${hs.review}`} data-testid="due-review">
        <p className={hs.reviewText}>
          <Icon name="repeat" /> <span>{t('today.due', { count: summary.due_reviews })}</span>
        </p>
        {onStartReview ? (
          <button type="button" className="btn small" onClick={onStartReview} disabled={anyBusy}>
            {startingOther === 'review' ? t('today.starting') : t('today.review.button', { count: summary.due_reviews, minutes: Math.round(REVIEW_BUDGET_S / 60) })}
          </button>
        ) : null}
      </div>
    ) : null;
  // Noisy recordings (P1-7): several of the last takes were too noisy to judge well, so say so before
  // the learner reads engine errors in a noisy room as their own decline.
  const noisy = summary.recent_recordings && summary.recent_recordings.noisy >= NOISY_HINT_MIN ? summary.recent_recordings : null;
  const noisyHint = noisy ? (
    <p className="notice info" data-testid="noisy-hint">
      <Icon name="mic" />
      <span>
        {t('home.noisy.body', { noisy: noisy.noisy, checked: noisy.checked })} <Link to="/onboarding/mic">{t('home.noisy.link')}</Link>
      </span>
    </p>
  ) : null;
  useEffect(() => {
    if (noisy) onEvent?.('noisy_hint_seen', { noisy: noisy.noisy, checked: noisy.checked });
    // Once per visit.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Focus sounds (P0-2): tiles with status, trend and a practice on just that sound.
  const tiles = summary.placement_done ? (
    <FocusSoundTiles
      focus={summary.focus_skills}
      skills={skills}
      now={now}
      busy={startingOther !== null && startingOther !== 'review' ? startingOther : anyBusy ? '' : null}
      onPractice={(id) => onPracticeSound?.(id)}
    />
  ) : null;

  // The same zone the streak and the week strip use, so the header and the strip agree near midnight.
  const todayLabel = new Intl.DateTimeFormat(locale, { weekday: 'long', day: 'numeric', month: 'long', timeZone: timezone() }).format(new Date());
  // Enter starts the one primary action when nothing else has focus (shown as a hint under it).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Not when another handler took the key (the command palette's Enter), on auto-repeat or mid-IME.
      if (e.key !== 'Enter' || e.defaultPrevented || e.repeat || e.isComposing || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
      const el = document.activeElement;
      if (el && el !== document.body && el.id !== 'main' && el.id !== 'today-h') return;
      if (document.querySelector('dialog[open]')) return;
      const primary = document.querySelector<HTMLElement>('[data-today-primary] .btn.primary');
      if (primary && !(primary as HTMLButtonElement).disabled) {
        e.preventDefault();
        primary.click();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  let hero: ReactNode;
  let heroCourse: CourseSummary | null = null;
  let rec: CourseSummary | null = null;
  let continueId: string | undefined;
  if (layout === 'new') {
    // The same pick as the Courses page, so the two never recommend different first lessons.
    const first = planCourses(ordered).primary;
    if (!summary.placement_done) {
      hero = (
        <div className={`card hero-card ${hs.hero}`}>
          <h2>{t('today.placement.title')}</h2>
          <p>{t('today.placement.body')}</p>
          <div className="actions">
            <Link className="btn primary" to="/placement">
              {t('today.placement.start')}
            </Link>
          </div>
          {first?.next_lesson_id ? (
            <p className="hero-alt">
              {textButton(
                lessonBusy === first.next_lesson_id ? t('lesson.starting') : t('home.new.orStart', { course: courseTitle(first), n: lessonNumber(first.next_lesson_id) }),
                () => onStartLesson(first.next_lesson_id!, first),
                lessonBusy !== null,
                'today-first-lesson',
              )}
            </p>
          ) : null}
        </div>
      );
      heroCourse = first;
    } else if (first) {
      heroCourse = first;
      hero = (
        <div className={`card hero-card today-course ${hs.hero}`}>
          <p className="eyebrow">{t('home.new.firstCourse')}</p>
          <CourseBadge course={first} />
          <h2>{courseTitle(first)}</h2>
          <p className="muted">{courseDescription(first)}</p>
          <p className="today-meta">
            <Icon name="path" /> {t('courses.meta', { lessons: first.lesson_count, minutes: first.estimated_minutes })}
          </p>
          <div className="actions">{lessonButton(first, true)}</div>
          <p className="hero-alt">{textButton(starting ? t('today.starting') : t('today.start', { minutes }), onStartSession, starting)}</p>
        </div>
      );
    } else hero = sessionCard;
  } else {
    // Same selection as the Courses page (planCourses).
    const plan = planCourses(ordered);
    const cont = plan.primary;
    rec = plan.recommended;
    // After the check, the coach's adaptive session leads (P0-1) and the course in progress becomes the
    // first row below. Before the check the coach has no focus sounds yet, so the course still leads.
    const sessionLeads = summary.placement_done || !cont;
    heroCourse = sessionLeads ? null : cont;
    continueId = sessionLeads && cont ? cont.id : undefined;
    hero = !sessionLeads && cont ? (
      <div className={`card hero-card today-course ${hs.hero}`}>
        <p className="eyebrow">{t('home.back.continue')}</p>
        <CourseBadge course={cont} />
        <h2>
          <Link className="today-course-link" to={`/courses/${cont.id}`}>
            {courseTitle(cont)}
          </Link>
        </h2>
        <CourseMeter course={cont} label={t('courses.progressLabel', { course: courseTitle(cont) })} />
        {cont.next_lesson_id ? (
          <p className="today-meta">
            <Icon name="path" /> {t('home.back.next', { n: lessonNumber(cont.next_lesson_id), total: cont.lesson_count })}
          </p>
        ) : null}
        <div className="actions">
          {lessonButton(cont, true, t(cont.lessons_completed > 0 ? 'courses.continueLesson' : 'courses.startLesson', { n: lessonNumber(cont.next_lesson_id ?? '1') }))}
        </div>
        <p className={hs.heroAlt}>{textButton(starting ? t('today.starting') : t('today.start', { minutes }), onStartSession, starting)}</p>
      </div>
    ) : (
      sessionCard
    );
  }
  // Every other course that still has a lesson to start: the one in progress first, then recommended next.
  const rank = (c: CourseSummary) => (c.id === continueId ? 2 : c.id === rec?.id ? 1 : 0);
  const others = ordered.filter((c) => c.id !== heroCourse?.id && c.next_lesson_id && !c.locked).sort((a, b) => rank(b) - rank(a));

  return (
    <section aria-labelledby="today-h" data-layout={layout} className={hs.home}>
      <header className={hs.head}>
        <p className={`caption ${hs.date}`}>{todayLabel}</p>
        <h1 id="today-h">{layout === 'new' ? t('home.new.title') : t('nav.today')}</h1>
        <p className="lead">{layout === 'new' ? t('home.new.lead') : t('home.back.lead')}</p>
      </header>

      {/* Reading order is visual order on every width (P1-9): next action, review, focus sounds, then the
          week and words, then the lessons. On wide screens the side column spans both rows. */}
      <div className={hs.grid}>
        <div className={hs.main}>
          <div data-today-primary="">
            {hero}
            <p className={`${hs.enterHint} kbd-hint`} aria-hidden="true">
              <kbd>Enter</kbd> {t('home.enterHint')}
            </p>
          </div>
          {resume}
          {review}
          {noisyHint}
          {tiles}
          {layout === 'new' ? (
            <p className={hs.allCourses}>
              <Link to="/courses">{t('home.link.courses')}</Link>
            </p>
          ) : null}
          {layout === 'new' ? (
            <FirstSteps
              placementDone={summary.placement_done}
              lessonsDone={lessonsDone}
              streakDays={summary.streak.current_days}
              first={heroCourse}
              lessonBusy={lessonBusy}
              onStartLesson={onStartLesson}
            />
          ) : null}
        </div>

        <aside className={hs.side} aria-label={t('home.side.label')}>
          {hasData && skills && summary.placement_done ? <OutcomeCard skills={skills} now={now} /> : null}
          {hasData ? (
            <WeekCard
              streak={summary.streak}
              activity={activity}
              minutes={summary.minutes_last_7_days}
              takes={summary.attempts_last_7_days}
              intro={layout === 'new' ? t('home.streak.zeroTitle') : undefined}
              goal={goal}
              onSetGoal={onSetGoal}
            />
          ) : null}
          {words && summary.attempts_total > 0 ? <WordsToPractice words={words} limit={3} /> : null}
          {recent ? <RecentTakes takes={recent} onOpen={() => onEvent?.('recent_take_open')} /> : null}
          {layout === 'returning' && !summary.placement_done ? (
            <p className="notice info today-placement">
              <Icon name="compass" />
              <span>
                {t('home.back.placement')} <Link to="/placement">{t('today.placement.start')}</Link>
              </span>
            </p>
          ) : null}
          <nav className={hs.more} aria-label={t('home.more.title')}>
            <Link to="/practice">{t('today.link.practice')}</Link>
            <Link to="/progress">{t('today.link.progress')}</Link>
          </nav>
        </aside>

        {layout === 'returning' ? (
          <div className={hs.lessonsArea}>
            <LessonList courses={others} recommendedId={rec?.id} continueId={continueId} lessonBusy={lessonBusy} onStartLesson={onStartLesson} />
          </div>
        ) : null}
      </div>
    </section>
  );
}

/** Home after onboarding: placement on first run, then courses, streak and words to practice. */
export function Today() {
  useT();
  const nav = useNavigate();
  const { me } = useAuth();
  const onEvent: OnEvent = (name, props) => track(me, name, props);
  const [data, setData] = useState<TodayData | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);
  const [startingOther, setStartingOther] = useState<StartingOther>(null);
  const lesson = useStartLesson();

  useEffect(() => {
    let cancelled = false;
    const soft = <T,>(p: Promise<T>) => p.catch(() => null);
    // The goal keeps "none set" (null) apart from "could not load" (undefined), so a failed call never offers a new goal.
    const goal = goalsApi.current().then(
      (g) => g ?? null,
      () => undefined,
    );
    Promise.all([
      progressApi.summary(),
      soft(coursesApi.list()),
      soft(coursesApi.practiceWords(3)),
      soft(progressApi.activity(7)),
      soft(progressApi.skills()),
      goal,
      soft(progressApi.recent(3)),
    ])
      .then(([summary, courses, words, activity, skills, goal, recent]) => {
        if (cancelled) return;
        setData({ summary, courses, words, activity, skills: skills?.skills ?? null, goal, recent: recent?.attempts ?? null });
        track(me, 'today_view', {
          layout: todayLayout(courses, summary),
          placement: summary.placement_done,
          tiles: Math.min(3, summary.focus_skills.length),
          due: summary.due_reviews,
          goal: goal ? goal.kind : goal === null ? 'none' : 'unknown',
        });
        if (goal?.met) track(me, 'goal_met_seen', { kind: goal.kind });
      })
      .catch((e) => !cancelled && setLoadError(toApiError(e).code));
    return () => {
      cancelled = true;
    };
    // Once per visit; `me` does not change while Today is open.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function start() {
    track(me, 'today_primary_start');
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

  /** A review of the due sounds, or a short practice on one focus sound. */
  async function startOther(what: 'review' | { skill: string }) {
    const key = what === 'review' ? 'review' : what.skill;
    if (what === 'review') track(me, 'today_review_start');
    else track(me, 'focus_tile_practice', { skill: what.skill });
    setStartingOther(key);
    setStartError(null);
    try {
      const s = await sessionApi.startWith(what === 'review' ? { kind: 'review', time_budget_s: REVIEW_BUDGET_S } : { time_budget_s: SOUND_BUDGET_S, focus_skills: [what.skill] });
      nav(`/session/${s.session_id}`);
    } catch (e) {
      setStartError(toApiError(e).code);
      setStartingOther(null);
    }
  }

  const minutes = Math.round(SESSION_BUDGET_S / 60);
  if (loadError)
    return (
      <section aria-labelledby="today-h">
        <h1 id="today-h">{t('nav.today')}</h1>
        <p className="muted">{t('today.loadError')}</p>
        <div className="actions">
          <button type="button" className="btn primary" onClick={() => void start()} disabled={starting}>
            {starting ? t('today.starting') : t('today.start', { minutes })}
          </button>
        </div>
        {startError ? <ErrorNotice code={startError} onRetry={() => void start()} /> : null}
      </section>
    );
  if (!data)
    return (
      <section aria-labelledby="today-h">
        <h1 id="today-h">{t('nav.today')}</h1>
        <PageSkeleton label={t('shell.loading')} />
      </section>
    );
  return (
    <>
      <TodayView
        data={data}
        onStartSession={() => void start()}
        starting={starting}
        onStartLesson={(id, c) => void lesson.start(id, { courseTitle: courseTitle(c) })}
        lessonBusy={lesson.busy}
        onStartReview={() => void startOther('review')}
        onPracticeSound={(skill) => void startOther({ skill })}
        startingOther={startingOther}
        onSetGoal={async () => {
          const g = await goalsApi.set(SUGGESTED_GOAL.kind, SUGGESTED_GOAL.target);
          track(me, 'goal_set', { kind: g.kind, target: g.target, from: 'today' });
          return g;
        }}
        onEvent={onEvent}
      />
      {startError ? <ErrorNotice code={startError} onRetry={() => void start()} /> : null}
      {lesson.error ? <ErrorNotice code={lesson.error} onRetry={lesson.clearError} /> : null}
    </>
  );
}
