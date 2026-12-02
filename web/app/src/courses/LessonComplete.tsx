import { useEffect, useRef, useState } from 'react';
import { Icon } from '../components/Icon';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { prefersReducedMotion, StreakFlame } from '../streak/StreakFlame';
import { streakIncreased } from '../streak/streakSeen';
import type { LessonOutcome, StreakChange } from './api';
import { percent, settleFrames, tweenAt } from './progressMath';
import { LESSON_BAR_VT } from './viewTransition';
import styles from './LessonComplete.module.css';

/** Storyboard (ms from open): scrim 0-120, card 120-320, bar 360-1360, sparkle ~1080, streak fire from 1150. */
export const LC_BAR_DELAY_MS = 360;
export const LC_BAR_MS = 1000;
export const LC_FLAME_DELAY_MS = 1150;

/**
 * The percentage follows the bar's own animation clock (so pausing or slowing it in DevTools keeps
 * the two in step); without one it follows the wall clock.
 */
function useCountTo(from: number, to: number, play: boolean, anim: { current: Animation | null }): number {
  const [v, setV] = useState(play ? from : to);
  useEffect(() => {
    if (!play) return;
    let raf = 0;
    const t0 = performance.now();
    const step = (now: number) => {
      const a = anim.current;
      const ms = a && typeof a.currentTime === 'number' ? a.currentTime - LC_BAR_DELAY_MS : now - t0 - LC_BAR_DELAY_MS;
      setV(tweenAt(from, to, Math.max(0, ms), LC_BAR_MS * 0.72));
      if (a ? a.playState !== 'finished' : ms < LC_BAR_MS) raf = requestAnimationFrame(step);
      else setV(to);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [from, to, play, anim]);
  return play ? v : to;
}

/**
 * The lesson-complete moment: a scrim, a centred card, and the course bar moving from where the
 * course was to where it is now, with a small overshoot that settles. Then "Next lesson".
 * Under reduced motion everything is shown in its final state.
 */
export function LessonComplete({
  outcome,
  streak,
  courseName,
  lessonIndex,
  totals,
  recordings,
  onNext,
  nextLabel,
  nextBusy,
  onToday,
  onDetails,
}: {
  outcome: LessonOutcome;
  streak: StreakChange | null | undefined;
  courseName: string;
  lessonIndex: number | null;
  /** The whole course, for the course-complete line ("6 lessons, about 30 minutes of practice"). */
  totals?: { lessons: number; minutes: number } | null;
  /** Recordings made in this lesson: the same number the summary page shows. */
  recordings: number;
  onNext: (() => void) | null;
  /** "Next lesson", or "Start TH sounds" when the course is finished. */
  nextLabel?: string;
  nextBusy: boolean;
  onToday: () => void;
  onDetails: () => void;
}) {
  useT();
  const [reduce] = useState(prefersReducedMotion);
  const cardRef = useRef<HTMLDivElement>(null);
  const h = useRef<HTMLHeadingElement>(null);
  const fill = useRef<HTMLElement>(null);
  const before = outcome.course_progress_before_0_1;
  const after = Math.max(before, outcome.course_progress_after_0_1);
  const barAnim = useRef<Animation | null>(null);
  const shown = useCountTo(before, after, !reduce, barAnim);
  const increased = streakIncreased(streak);
  const finishedCourse = outcome.next_lesson_id === null;
  // Course complete always shows the streak; a lesson shows it only when it went up.
  const flame = streak && (increased || (finishedCourse && streak.after_days > 0)) ? streak : null;
  const finished = outcome.next_lesson_id === null;

  useEffect(() => h.current?.focus(), []);

  useEffect(() => {
    const el = fill.current;
    if (!el) return;
    const frames = settleFrames(before, after);
    if (reduce || typeof el.animate !== 'function') {
      el.style.transform = `scaleX(${after})`;
      return;
    }
    const a = el.animate(
      frames.map((f, i) => ({
        offset: f.offset,
        transform: `scaleX(${f.value})`,
        easing: i === 0 ? 'cubic-bezier(0.2, 0, 0, 1)' : 'cubic-bezier(0.65, 0, 0.35, 1)',
      })),
      { duration: LC_BAR_MS, delay: LC_BAR_DELAY_MS, fill: 'both' },
    );
    barAnim.current = a;
    return () => {
      barAnim.current = null;
      a.cancel();
    };
  }, [before, after, reduce]);

  // A small focus loop inside the dialog; Escape shows the details underneath.
  useEffect(() => {
    function onKeyDown(e: globalThis.KeyboardEvent) {
      if (e.key === 'Escape') {
        e.preventDefault();
        onDetails();
        return;
      }
      if (e.key !== 'Tab' || !cardRef.current) return;
      const f = [...cardRef.current.querySelectorAll<HTMLElement>('button:not([disabled]), a[href]')];
      if (!f.length) return;
      const first = f[0];
      const last = f[f.length - 1];
      const inside = cardRef.current.contains(document.activeElement);
      if (e.shiftKey && (!inside || document.activeElement === first || document.activeElement === h.current)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (!inside || document.activeElement === last)) {
        e.preventDefault();
        first.focus();
      }
    }
    document.addEventListener('keydown', onKeyDown);
    return () => document.removeEventListener('keydown', onKeyDown);
  }, [onDetails]);

  const pctAfter = percent(after);
  return (
    <div className={styles.scrim} data-reduced={reduce || undefined}>
      <div
        ref={cardRef}
        className={styles.card}
        role="dialog"
        aria-modal="true"
        aria-labelledby="lc-h"
        aria-describedby="lc-line"
        data-testid="lesson-complete"
        data-course-done={finished || undefined}
      >
        <p className={styles.eyebrow}>
          {lessonIndex ? t('lesson.complete.eyebrow', { course: courseName, n: lessonIndex }) : courseName}
        </p>
        <span className={styles.badge} aria-hidden="true">
          <Icon name="check" />
        </span>
        <h1 id="lc-h" ref={h} tabIndex={-1} className={styles.title}>
          {finished ? t('lesson.complete.courseDone') : t('lesson.complete.title')}
        </h1>
        <p id="lc-line" className={styles.line}>
          {finished ? t('lesson.complete.finishedLine', { course: courseName }) : t('lesson.complete.line', { course: courseName, pct: pctAfter })}
          {outcome.score_0_100 !== null ? (
            <>
              {' '}
              {t('lesson.complete.score', { score: outcome.score_0_100, count: recordings })}
            </>
          ) : null}
        </p>
        {finished && totals ? <p className={styles.totals}>{t('lesson.complete.practiceTotal', { lessons: totals.lessons, minutes: totals.minutes })}</p> : null}

        <div className={styles.meter}>
          <p className={styles.pct} aria-hidden="true">
            <span className={styles.pctNum}>{percent(shown)}</span>
            <span className={styles.pctSign}>%</span>
          </p>
          <div
            className={styles.track}
            style={{ viewTransitionName: LESSON_BAR_VT }}
            role="progressbar"
            aria-label={t('lesson.complete.barLabel', { course: courseName })}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={pctAfter}
            aria-valuetext={t('lesson.complete.barText', { from: percent(before), to: pctAfter })}
          >
            <i ref={fill} className={styles.fill} style={{ transform: `scaleX(${reduce ? after : before})` }} />
          </div>
          <span className={styles.sparkles} style={{ left: `${after * 100}%` }} aria-hidden="true">
            <svg viewBox="0 0 24 24" className={styles.sparkle}>
              <path d="M12 2.5l1.9 7.6 7.6 1.9-7.6 1.9L12 21.5l-1.9-7.6L2.5 12l7.6-1.9z" />
            </svg>
            <svg viewBox="0 0 24 24" className={`${styles.sparkle} ${styles.sparkleSmall}`}>
              <path d="M12 2.5l1.9 7.6 7.6 1.9-7.6 1.9L12 21.5l-1.9-7.6L2.5 12l7.6-1.9z" />
            </svg>
            {finished ? (
              <svg viewBox="0 0 24 24" className={`${styles.sparkle} ${styles.sparkleThird}`}>
                <path d="M12 2.5l1.9 7.6 7.6 1.9-7.6 1.9L12 21.5l-1.9-7.6L2.5 12l7.6-1.9z" />
              </svg>
            ) : null}
          </span>
          {finished ? (
            // One sparkle burst along the full bar, left to right.
            <span className={styles.burst} aria-hidden="true">
              {[0.08, 0.3, 0.52, 0.74, 0.94].map((x, i) => (
                <svg key={x} viewBox="0 0 24 24" className={styles.burstStar} style={{ left: `${x * 100}%`, ['--b' as string]: i }}>
                  <path d="M12 2.5l1.9 7.6 7.6 1.9-7.6 1.9L12 21.5l-1.9-7.6L2.5 12l7.6-1.9z" />
                </svg>
              ))}
            </span>
          ) : null}
        </div>

        {flame ? (
          <p className={styles.streak}>
            <StreakFlame days={flame.after_days} from={flame.before_days} celebrate={increased} size="md" delayMs={LC_FLAME_DELAY_MS} />
            <span>{t('lesson.complete.streak', { days: flame.after_days })}</span>
          </p>
        ) : null}

        <div className={`actions ${styles.actions}`}>
          <button type="button" className={onNext ? 'btn' : 'btn primary'} onClick={onToday}>
            {t('lesson.complete.today')}
          </button>
          {onNext ? (
            <button type="button" className="btn primary" onClick={onNext} disabled={nextBusy} data-testid="next-lesson">
              {nextBusy ? t('lesson.starting') : nextLabel || t('lesson.complete.next')}
              {nextBusy ? null : <Icon name="trend-flat" />}
            </button>
          ) : null}
        </div>
        <button type="button" className={styles.details} onClick={onDetails}>
          {t('lesson.complete.details')}
        </button>
      </div>
    </div>
  );
}
