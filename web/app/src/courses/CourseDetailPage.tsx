import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router';
import { toApiError } from '../api/client';
import { Icon } from '../components/Icon';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { skillLabel } from '../practice/kinds';
import { coursesApi, type CourseDetail, type Lesson } from './api';
import { CourseBadge, CourseMeter } from './CourseParts';
import { courseDescription, courseTitle, lessonTitle } from './courseText';
import { useStartLesson } from './useStartLesson';
import { WordsToPractice } from './WordsToPractice';
import styles from './Courses.module.css';

export type PathState = 'completed' | 'current' | 'upcoming' | 'locked';

/**
 * Where each lesson sits on the path: done, the one to do now (in progress, else the course's
 * next lesson), the one right after it, and the rest still locked.
 */
export function pathStates(course: Pick<CourseDetail, 'lessons' | 'next_lesson_id'>): PathState[] {
  const current = course.lessons.find((l) => l.status === 'in_progress')?.id ?? course.next_lesson_id;
  let seenCurrent = false;
  let upcomingGiven = false;
  return course.lessons.map((l) => {
    if (l.id === current) {
      seenCurrent = true;
      return 'current';
    }
    if (l.status === 'completed') return 'completed';
    if (seenCurrent && !upcomingGiven) {
      upcomingGiven = true;
      return 'upcoming';
    }
    return l.status === 'locked' ? 'locked' : 'upcoming';
  });
}

function LessonNode({ state, order }: { state: PathState; order: number }) {
  return (
    <span className={styles.node} data-state={state} aria-hidden="true">
      {state === 'completed' ? <Icon name="check" /> : state === 'locked' ? <Icon name="lock" /> : order}
    </span>
  );
}

function stateWord(state: PathState, l: Lesson): string {
  if (state === 'completed') return l.best_score_0_100 !== null ? t('courses.path.doneScore', { score: l.best_score_0_100 }) : t('courses.path.done');
  if (state === 'current') return l.status === 'in_progress' ? t('courses.path.inProgress') : t('courses.path.now');
  if (state === 'upcoming') return t('courses.path.next');
  return t('courses.path.locked');
}

/** One course: its lessons as a vertical path; the current lesson carries the one primary button. */
export function CourseDetailPage() {
  useT();
  const { courseId = '' } = useParams();
  const [course, setCourse] = useState<CourseDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const lesson = useStartLesson();

  useEffect(() => {
    let cancelled = false;
    coursesApi
      .get(courseId)
      .then((c) => !cancelled && setCourse(c))
      .catch((e) => !cancelled && setError(toApiError(e).code));
    return () => {
      cancelled = true;
    };
  }, [courseId, reload]);

  if (error)
    return (
      <ErrorNotice
        code={error}
        onRetry={() => {
          setError(null);
          setReload((n) => n + 1);
        }}
      />
    );
  if (!course) return <PageSkeleton label={t('shell.loading')} />;

  const title = courseTitle(course);
  const states = pathStates(course);
  const start = (l: Lesson) => void lesson.start(l.id, { courseTitle: title });
  return (
    <section aria-labelledby="course-h">
      <p className={styles.back}>
        <Link to="/courses">
          <Icon name="back" /> {t('courses.all')}
        </Link>
      </p>
      <CourseBadge course={course} />
      <h1 id="course-h" className={styles.detailTitle}>
        {title}
      </h1>
      <p className="lead" style={{ marginBottom: 'var(--space-3)' }}>
        {courseDescription(course)}
      </p>
      {course.kind === 'generated' ? (
        <p className={`${styles.forYouWhy} ${styles.forYouDetail}`}>
          <Icon name="sparkle" /> <span>{t('courses.forYou.detail', { count: course.lesson_count })}</span>
        </p>
      ) : null}
      <div className="card">
        <CourseMeter course={course} label={t('courses.progressLabel', { course: title })} />
        <p className={styles.meta} style={{ marginBottom: 0 }}>
          <Icon name="path" /> {t('courses.meta', { lessons: course.lesson_count, minutes: course.estimated_minutes })}
        </p>
      </div>

      <h2>{t('courses.path.title')}</h2>
      {lesson.error ? (
        <ErrorNotice code={lesson.error} onRetry={() => (course.next_lesson_id ? void lesson.start(course.next_lesson_id, { courseTitle: title }) : lesson.clearError())} />
      ) : null}
      <ol className={styles.path} aria-label={t('courses.path.label', { course: title })}>
        {course.lessons.map((l, i) => {
          const state = states[i];
          const skills = [...new Set(l.skills.map((s) => skillLabel(s)).filter(Boolean))].join(' · ');
          return (
            <li key={l.id} className={styles.step} data-state={state} aria-current={state === 'current' ? 'step' : undefined}>
              <LessonNode state={state} order={l.order} />
              <div className={styles.stepBody}>
                <p className={styles.stepState}>
                  <span className="visually-hidden">{t('courses.path.lessonN', { n: l.order })}: </span>
                  {stateWord(state, l)}
                </p>
                <h3 className={styles.stepTitle}>{lessonTitle(l)}</h3>
                <p className={styles.stepMeta}>
                  {skills ? (
                    <span lang="en" className={styles.stepSkills}>
                      {skills}
                    </span>
                  ) : null}
                  <span>{t('courses.path.items', { items: l.item_count, minutes: l.estimated_minutes })}</span>
                </p>
                {state === 'current' ? (
                  <button type="button" className="btn primary" onClick={() => start(l)} disabled={lesson.busy !== null} data-testid="start-lesson">
                    {lesson.busy === l.id ? t('lesson.starting') : l.status === 'in_progress' ? t('courses.continueLesson', { n: l.order }) : t('courses.startLesson', { n: l.order })}
                  </button>
                ) : state === 'completed' ? (
                  <button type="button" className={styles.again} onClick={() => start(l)} disabled={lesson.busy !== null}>
                    <Icon name="repeat" /> {lesson.busy === l.id ? t('lesson.starting') : t('courses.path.again')}
                  </button>
                ) : null}
              </div>
            </li>
          );
        })}
      </ol>

      <WordsToPractice limit={3} />
      <p className={styles.flat}>
        <Link to="/practice">{t('courses.flatLink')}</Link>
      </p>
    </section>
  );
}
