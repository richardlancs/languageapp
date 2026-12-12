import { Icon } from '../components/Icon';
import { t } from '../i18n/i18n';
import type { CourseSummary } from './api';
import { percent } from './progressMath';
import styles from './Courses.module.css';

/**
 * "Recommended": icon plus word, never colour alone. Your words (the generated course) is named
 * by its title, so it gets no second badge.
 */
export function CourseBadge({ course }: { course: Pick<CourseSummary, 'recommended' | 'kind'> }) {
  return (
    <span className={styles.badges}>
      {course.recommended ? (
        <span className={`${styles.badge} ${styles.badgeRec}`}>
          <Icon name="target" /> {t('courses.badge.recommended')}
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
        {course.lesson_count > 0 && course.lesson_count <= 12 ? (
          // One bar per lesson (the mark's motif, carrying real progress).
          <span className={styles.segments} aria-hidden="true">
            {Array.from({ length: course.lesson_count }, (_, i) => (
              <b key={i} data-done={i < course.lessons_completed || undefined} />
            ))}
          </span>
        ) : (
          <i style={{ transform: `scaleX(${course.progress_0_1})` }} />
        )}
      </div>
      <span className={styles.meterText}>{text}</span>
    </div>
  );
}
