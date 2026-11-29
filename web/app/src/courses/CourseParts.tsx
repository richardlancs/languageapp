import { Icon } from '../components/Icon';
import { t } from '../i18n/i18n';
import type { CourseSummary } from './api';
import { percent } from './progressMath';
import styles from './Courses.module.css';

/** "Recommended" or "Made for you": icon plus word, never colour alone. */
export function CourseBadge({ course }: { course: Pick<CourseSummary, 'recommended' | 'kind'> }) {
  return (
    <span className={styles.badges}>
      {course.recommended ? (
        <span className={`${styles.badge} ${styles.badgeRec}`}>
          <Icon name="target" /> {t('courses.badge.recommended')}
        </span>
      ) : null}
      {course.kind === 'generated' ? (
        <span className={`${styles.badge} ${styles.badgeForYou}`}>
          <Icon name="sparkle" /> {t('courses.badge.forYou')}
        </span>
      ) : null}
    </span>
  );
}

/** Course progress: a thin bar plus "2 of 6 lessons" in words. */
export function CourseMeter({ course, label }: { course: Pick<CourseSummary, 'lessons_completed' | 'lesson_count' | 'progress_0_1'>; label: string }) {
  const text = t('courses.progress', { done: course.lessons_completed, total: course.lesson_count });
  const pct = percent(course.progress_0_1);
  return (
    <div className={styles.meter}>
      <div
        className={styles.meterTrack}
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        aria-valuetext={text}
      >
        <i style={{ transform: `scaleX(${course.progress_0_1})` }} />
      </div>
      <span className={styles.meterText}>{text}</span>
    </div>
  );
}
