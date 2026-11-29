import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import { toApiError } from '../api/client';
import { Icon } from '../components/Icon';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { coursesApi, lessonNumber, orderCourses, type CourseSummary, type PracticeWord } from './api';
import { CourseBadge, CourseMeter } from './CourseParts';
import { courseDescription, courseTitle } from './courseText';
import { useStartLesson } from './useStartLesson';
import styles from './Courses.module.css';

function nextLabel(c: CourseSummary): string {
  if (!c.next_lesson_id) return t('courses.review');
  const n = lessonNumber(c.next_lesson_id);
  return c.lessons_completed > 0 ? t('courses.continueLesson', { n }) : t('courses.startLesson', { n });
}

/** For you: the course is built from the practice-words engine; show which words feed it. */
function ForYouWhy({ words }: { words: PracticeWord[] | null }) {
  return (
    <div className={styles.forYouWhy}>
      <p>{t('courses.forYou.why')}</p>
      {words && words.length ? (
        <p className={styles.forYouWords}>
          <span className="visually-hidden">{t('courses.forYou.wordsLabel')}</span>
          {words.slice(0, 3).map((w) => (
            <span key={w.item_id} className={styles.chip} lang="en">
              {w.word}
            </span>
          ))}
        </p>
      ) : null}
    </div>
  );
}

function courseList(list: CourseSummary[]) {
  return (
          <ul className={styles.grid}>
            {list.map((c) => (
              <li key={c.id}>
                <Link to={`/courses/${c.id}`} className={`card ${styles.courseCard} lesson-card`} aria-describedby={`d-${c.id}`}>
                  <CourseBadge course={c} />
                  <span className={styles.cardTitle}>{courseTitle(c)}</span>
                  <span id={`d-${c.id}`} className={styles.desc}>
                    {courseDescription(c)}
                  </span>
                  {c.kind === 'generated' ? <span className={styles.forYouNote}>{t('courses.forYou.short')}</span> : null}
                  <span className={styles.cardFoot}>
                    <span className={styles.meterText}>{t('courses.progress', { done: c.lessons_completed, total: c.lesson_count })}</span>
                    <span className={styles.miniTrack} aria-hidden="true">
                      <i style={{ transform: `scaleX(${c.progress_0_1})` }} />
                    </span>
                    <Icon name="chevron" />
                  </span>
                </Link>
              </li>
            ))}
          </ul>
  );
}

/** Courses: the main learning path. Recommended first, For you next, then the rest. */
export function CoursesPage() {
  useT();
  const [courses, setCourses] = useState<CourseSummary[] | null>(null);
  const [words, setWords] = useState<PracticeWord[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const lesson = useStartLesson();

  useEffect(() => {
    let cancelled = false;
    coursesApi
      .list()
      .then((c) => !cancelled && setCourses(orderCourses(c)))
      .catch((e) => !cancelled && setError(toApiError(e).code));
    coursesApi
      .practiceWords(3)
      .then((w) => !cancelled && setWords(w))
      .catch(() => !cancelled && setWords([]));
    return () => {
      cancelled = true;
    };
  }, [reload]);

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

  const [featured, ...others] = courses ?? [];
  const byActivity = (a: CourseSummary, b: CourseSummary) => (Date.parse(b.last_activity_at ?? '') || 0) - (Date.parse(a.last_activity_at ?? '') || 0);
  const started = others.filter((c) => c.status === 'in_progress').sort(byActivity);
  const rest = others.filter((c) => c.status !== 'in_progress');
  return (
    <section aria-labelledby="courses-h">
      <h1 id="courses-h">{t('courses.title')}</h1>
      <p className="lead">{t('courses.lead')}</p>
      {!courses ? <PageSkeleton label={t('shell.loading')} /> : null}

      {featured ? (
        <article className={`card ${styles.featured}`} aria-labelledby={`c-${featured.id}`}>
          <CourseBadge course={featured} />
          <h2 id={`c-${featured.id}`} className={styles.cardTitle}>
            <Link to={`/courses/${featured.id}`}>{courseTitle(featured)}</Link>
          </h2>
          <p className={styles.desc}>{courseDescription(featured)}</p>
          {featured.kind === 'generated' ? <ForYouWhy words={words} /> : null}
          <CourseMeter course={featured} label={t('courses.progressLabel', { course: courseTitle(featured) })} />
          <p className={styles.meta}>
            <Icon name="path" /> {t('courses.meta', { lessons: featured.lesson_count, minutes: featured.estimated_minutes })}
          </p>
          <div className={styles.featuredActions}>
            <Link className="btn" to={`/courses/${featured.id}`}>
              {t('courses.seeLessons')}
            </Link>
            {featured.next_lesson_id ? (
              <button
                type="button"
                className="btn primary"
                disabled={lesson.busy !== null}
                onClick={() => void lesson.start(featured.next_lesson_id!, { courseTitle: courseTitle(featured) })}
              >
                {lesson.busy === featured.next_lesson_id ? t('lesson.starting') : nextLabel(featured)}
              </button>
            ) : null}
          </div>
          {lesson.error ? <ErrorNotice code={lesson.error} onRetry={() => featured.next_lesson_id && void lesson.start(featured.next_lesson_id)} /> : null}
        </article>
      ) : null}

      {started.length ? (
        <>
          <h2 className={styles.sectionTitle}>{t('courses.inProgress')}</h2>
          {courseList(started)}
        </>
      ) : null}
      {rest.length ? (
        <>
          <h2 className={styles.sectionTitle}>{t('courses.more')}</h2>
          {courseList(rest)}
        </>
      ) : null}

      <p className={styles.flat}>
        <Link to="/practice">{t('courses.flatLink')}</Link>
      </p>
    </section>
  );
}
