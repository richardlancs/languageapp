import { t } from '../i18n/i18n';
import { lessonFraction, lessonStep } from './progressMath';
import { LESSON_BAR_VT } from './viewTransition';

/**
 * Lesson progress at the top of a lesson session: "3 of 8" and a bar of answered items that grows
 * (never jumps back) as each take is scored or skipped.
 */
export function LessonProgress({
  stepsDone,
  itemCount,
  step: onScreen,
  scoredNow = false,
  title,
}: {
  stepsDone: number;
  itemCount: number;
  /** The item on screen (1-based); defaults to the one after the answered ones. */
  step?: number;
  scoredNow?: boolean;
  /** "R and L · Lesson 2", when known. */
  title?: string | null;
}) {
  const step = onScreen ? Math.max(1, Math.min(itemCount, onScreen)) : lessonStep(stepsDone, itemCount);
  const frac = lessonFraction(stepsDone, itemCount, scoredNow);
  const label = t('lesson.progress.step', { step, total: itemCount });
  const pct = Math.round(frac * 100);
  return (
    <div className="lesson-progress" style={{ viewTransitionName: LESSON_BAR_VT }}>
      <p className="lesson-progress-text">
        {title ? <span className="lesson-progress-title">{title}</span> : <span />}
        <span className="lesson-progress-step" data-testid="lesson-progress">
          {label}
        </span>
      </p>
      <div
        className="lesson-bar"
        role="progressbar"
        aria-label={t('lesson.progress.label')}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        aria-valuetext={t('lesson.progress.valuetext', { done: stepsDone + (scoredNow ? 1 : 0), total: itemCount })}
      >
        <i style={{ transform: `scaleX(${frac})` }} />
      </div>
    </div>
  );
}
