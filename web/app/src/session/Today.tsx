import { useEffect, useState, type ReactNode } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { Activity, ProgressSummary, Streak } from '../api/types';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { skillName } from '../i18n/skillName';
import { progressApi, SESSION_BUDGET_S, sessionApi, timezone } from './api';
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

/** The stats row: streak (the fire, which celebrates once after it goes up), lessons, minutes, recordings. */
function StatTiles({ summary, lessonsDone }: { summary: ProgressSummary; lessonsDone: number }) {
  const { streak } = summary;
  const fire = useStreakCelebration(streak);
  return (
    <dl className={`card ${hs.stats}`} aria-label={t('home.stats.label')}>
      <div className={`${hs.stat} ${hs.statStreak}`}>
        <dt>{t('home.stats.streak')}</dt>
        <dd>
          <span className={hs.statFlame}>
            <StreakFlame days={streak.current_days} from={fire.from} celebrate={fire.play} size="md" />
          </span>
          {streak.best_days > 0 ? <span className={hs.statNote}>{t('home.stats.best', { days: streak.best_days })}</span> : null}
        </dd>
      </div>
      <div className={hs.stat}>
        <dt>{t('home.stats.lessons')}</dt>
        <dd>
          <Icon name="path" className={hs.statIcon} />
          <span className={hs.statValue}>{lessonsDone}</span>
        </dd>
      </div>
      <div className={hs.stat}>
        <dt>{t('home.stats.minutes')}</dt>
        <dd>
          <Icon name="slow" className={hs.statIcon} />
          <span className={hs.statValue}>{summary.minutes_last_7_days}</span>
        </dd>
      </div>
      <div className={hs.stat}>
        <dt>{t('home.stats.recordings')}</dt>
        <dd>
          <Icon name="mic" className={hs.statIcon} />
          <span className={hs.statValue}>{summary.attempts_total}</span>
        </dd>
      </div>
    </dl>
  );
}

/** This week: the streak in words, its notes, and the last 7 days. */
function WeekCard({ streak, activity, minutes, intro }: { streak: Streak; activity: Activity | null; minutes: number; intro?: string }) {
  const zero = streak.current_days === 0;
  return (
    <section className="card today-streak" aria-labelledby="week-h">
      <h2 id="week-h" className={hs.sideTitle}>
        {t('home.week.label')}
      </h2>
      <p className="streak-line">{zero && intro ? intro : streakText(streak)}</p>
      {zero ? <p className="muted streak-note">{t('home.streak.zero')}</p> : null}
      {streakNotes(streak).map((n) => (
        <p key={n} className="muted streak-note">
          {n}
        </p>
      ))}
      {activity ? <WeekStrip activity={activity} minutes={minutes} /> : null}
    </section>
  );
}

function WeekStrip({ activity, minutes }: { activity: Activity; minutes: number }) {
  const [now] = useState(() => new Date());
  const days = weekDays(activity, now, timezone());
  const count = days.filter((d) => d.practiced).length;
  return (
    <div className="week">
      <p className="week-summary">{t('home.week.summary', { days: count, minutes })}</p>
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
 * "Your first steps" (new learners): the check, the first lesson and a short streak, with how far
 * along they are. Only the next step gets an action, so the hero stays the one primary.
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
  const steps: { id: string; icon: IconName; title: string; body: string; done: boolean; action: ReactNode }[] = [
    {
      id: 'check',
      icon: 'compass',
      title: t('home.steps.check.title'),
      body: t('home.steps.check.body'),
      done: placementDone,
      // The hero card above is the check's one call to action; the list only shows where it stands.
      action: null,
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
  lessonBusy,
  onStartLesson,
}: {
  courses: CourseSummary[];
  /** The course Courses also shows as "Recommended next" (returning learners). */
  recommendedId?: string;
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
          <li key={c.id} className={hs.lesson} data-testid={c.id === recommendedId ? 'recommended-next' : 'home-lesson'}>
            <div className={hs.lessonText}>
              {c.id === recommendedId ? <span className="eyebrow">{t('home.back.recommendedNext')}</span> : null}
              <CourseBadge course={c} />
              <Link className={hs.lessonTitle} to={`/courses/${c.id}`}>
                {courseTitle(c)}
              </Link>
              <CourseMeter course={c} label={t('courses.progressLabel', { course: courseTitle(c) })} />
            </div>
            {/* One weight per role: only the recommended row keeps a bordered button; the rest are quiet, so
                the hero stays the one obvious start. */}
            {c.next_lesson_id ? (
              <button type="button" className={c.id === recommendedId ? 'btn small' : 'btn quiet small'} disabled={lessonBusy !== null} onClick={() => onStartLesson(c.next_lesson_id!, c)}>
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

export interface TodayData {
  summary: ProgressSummary;
  /** null: the courses could not be loaded. */
  courses: CourseSummary[] | null;
  words: PracticeWord[] | null;
  activity: Activity | null;
}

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
}: {
  data: TodayData;
  onStartSession: () => void;
  starting: boolean;
  onStartLesson: (lessonId: string, course: CourseSummary) => void;
  lessonBusy: string | null;
}) {
  const { locale } = useT();
  const { summary, courses, words, activity } = data;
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
  const sessionCard = (
    <div className={`card hero-card ${hs.hero}`}>
      <h2>{t('today.session.title', { minutes })}</h2>
      <p>{t('today.session.body')}</p>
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
  const due =
    summary.due_reviews > 0 ? (
      <p className="today-due">
        <Icon name="repeat" /> <span>{t('today.due', { count: summary.due_reviews })}</span>
      </p>
    ) : null;
  const focus = summary.placement_done && summary.focus_skills.length ? (
    <section aria-labelledby="focus-h">
      <h2 id="focus-h" className={hs.sideTitle}>
        {t('today.focus.title')}
      </h2>
      <ul className="row" style={{ listStyle: 'none', padding: 0 }} aria-label={t('today.focus.label')}>
        {summary.focus_skills.map((s) => (
          <li key={s} className="badge v-unsure">
            {skillName(s)}
          </li>
        ))}
      </ul>
    </section>
  ) : null;

  const todayLabel = new Intl.DateTimeFormat(locale, { weekday: 'long', day: 'numeric', month: 'long' }).format(new Date());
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
    heroCourse = cont;
    hero = cont ? (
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
  // Every other course that still has a lesson to start, recommended next first.
  const others = ordered
    .filter((c) => c.id !== heroCourse?.id && c.next_lesson_id && !c.locked)
    .sort((a, b) => Number(b.id === rec?.id) - Number(a.id === rec?.id));

  return (
    <section aria-labelledby="today-h" data-layout={layout} className={hs.home}>
      <header className={hs.head}>
        <p className={`caption ${hs.date}`}>{todayLabel}</p>
        <h1 id="today-h">{layout === 'new' ? t('home.new.title') : t('nav.today')}</h1>
        <p className="lead">{layout === 'new' ? t('home.new.lead') : t('home.back.lead')}</p>
      </header>

      <div className={hs.grid}>
        <div className={hs.main}>
          <div data-today-primary="">
            {hero}
            <p className={`${hs.enterHint} kbd-hint`} aria-hidden="true">
              <kbd>Enter</kbd> {t('home.enterHint')}
            </p>
          </div>
          {resume}
          {layout === 'new' ? (
            <p className={hs.allCourses}>
              <Link to="/courses">{t('home.link.courses')}</Link>
            </p>
          ) : (
            <LessonList courses={others} recommendedId={rec?.id} lessonBusy={lessonBusy} onStartLesson={onStartLesson} />
          )}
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
          {hasData ? <StatTiles summary={summary} lessonsDone={lessonsDone} /> : null}
          {hasData ? <WeekCard streak={summary.streak} activity={activity} minutes={summary.minutes_last_7_days} intro={layout === 'new' ? t('home.streak.zeroTitle') : undefined} /> : null}
          {due}
          {words && summary.attempts_total > 0 ? <WordsToPractice words={words} limit={4} /> : null}
          {layout === 'returning' && !summary.placement_done ? (
            <p className="notice info today-placement">
              <Icon name="compass" />
              <span>
                {t('home.back.placement')} <Link to="/placement">{t('today.placement.start')}</Link>
              </span>
            </p>
          ) : null}
          {focus}
          <nav className={hs.more} aria-label={t('home.more.title')}>
            <Link to="/practice">{t('today.link.practice')}</Link>
            <Link to="/progress">{t('today.link.progress')}</Link>
          </nav>
        </aside>
      </div>
    </section>
  );
}

/** Home after onboarding: placement on first run, then courses, streak and words to practice. */
export function Today() {
  useT();
  const nav = useNavigate();
  const [data, setData] = useState<TodayData | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);
  const lesson = useStartLesson();

  useEffect(() => {
    let cancelled = false;
    const soft = <T,>(p: Promise<T>) => p.catch(() => null);
    Promise.all([progressApi.summary(), soft(coursesApi.list()), soft(coursesApi.practiceWords(4)), soft(progressApi.activity(7))])
      .then(([summary, courses, words, activity]) => !cancelled && setData({ summary, courses, words, activity }))
      .catch((e) => !cancelled && setLoadError(toApiError(e).code));
    return () => {
      cancelled = true;
    };
  }, []);

  async function start() {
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
      />
      {startError ? <ErrorNotice code={startError} onRetry={() => void start()} /> : null}
      {lesson.error ? <ErrorNotice code={lesson.error} onRetry={lesson.clearError} /> : null}
    </>
  );
}
