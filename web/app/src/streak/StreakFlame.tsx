import { useEffect, useId, useRef, useState } from 'react';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { RollingNumber } from './RollingNumber';
import styles from './StreakFlame.module.css';

/** Length of the celebration (CSS: --flame-celebrate, 2.4 × --motion-celebrate). */
export const FLAME_CELEBRATE_MS = 1200;

export function prefersReducedMotion(): boolean {
  return typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
}

const EMBERS = [
  { x: -9, d: 0, s: 1 },
  { x: 7, d: 90, s: 0.8 },
  { x: -2, d: 180, s: 0.9 },
  { x: 11, d: 260, s: 0.7 },
];

export type FlameSize = 'sm' | 'md' | 'lg';

/**
 * The streak fire. Idle: a slow, small flicker while the streak is alive (grey and still at 0).
 * Celebrate (streak went up): the flame winds up, grows and flickers, a few embers rise and the
 * number rolls from the old count to the new one, about 1.2 s in all. Reduced motion shows the
 * final state at once. Either way a polite live region says the new streak in words.
 */
export function StreakFlame({
  days,
  from,
  celebrate = false,
  delayMs = 0,
  size = 'sm',
  showNumber = true,
  className,
}: {
  days: number;
  /** The streak before the increase; the number rolls from here. */
  from?: number;
  celebrate?: boolean;
  /** Start the celebration after this long (to follow another animation). */
  delayMs?: number;
  size?: FlameSize;
  showNumber?: boolean;
  className?: string;
}) {
  useT();
  const id = useId().replace(/:/g, '');
  const [finished, setFinished] = useState(false);
  const svg = useRef<SVGSVGElement>(null);
  const [announce, setAnnounce] = useState('');
  const reduce = prefersReducedMotion();

  useEffect(() => {
    if (!celebrate) return;
    // The live region is in the DOM first, then gets its text, so screen readers hear it.
    const say = window.setTimeout(() => setAnnounce(t('streak.announce', { days })), reduce ? 50 : delayMs + 400);
    if (reduce) return () => window.clearTimeout(say);
    // Ends when the flame's own animation ends (so it can be paused or slowed in DevTools), with a
    // fallback in case animations never run (a background tab).
    const el = svg.current;
    const end = (e: AnimationEvent) => e.target === el && setFinished(true);
    el?.addEventListener('animationend', end);
    const done = window.setTimeout(() => setFinished(true), delayMs + FLAME_CELEBRATE_MS * 4);
    return () => {
      window.clearTimeout(say);
      window.clearTimeout(done);
      el?.removeEventListener('animationend', end);
    };
  }, [celebrate, days, delayMs, reduce]);

  const playing = celebrate && !reduce && !finished;
  const lit = days > 0;
  const before = from ?? Math.max(0, days - 1);
  return (
    <span
      className={[styles.root, className].filter(Boolean).join(' ')}
      data-size={size}
      data-lit={lit || undefined}
      data-celebrate={playing || undefined}
      data-testid="streak-flame"
      style={{ ['--flame-delay' as string]: `${delayMs}ms` }}
    >
      <span className={styles.art} aria-hidden="true">
        <span className={styles.glow} />
        <svg ref={svg} className={styles.flame} viewBox="0 0 48 56" focusable="false">
          <defs>
            <linearGradient id={`${id}-o`} x1="0" y1="1" x2="0" y2="0">
              <stop offset="0" className={styles.stopOuterLow} />
              <stop offset="1" className={styles.stopOuterHigh} />
            </linearGradient>
            <linearGradient id={`${id}-i`} x1="0" y1="1" x2="0" y2="0">
              <stop offset="0" className={styles.stopInnerLow} />
              <stop offset="1" className={styles.stopInnerHigh} />
            </linearGradient>
          </defs>
          <g className={styles.outer}>
            <path
              d="M24 2.5c1.6 7.4 8.6 12.3 12.2 20.2 3.9 8.6 2.6 18.6-3.6 24.6A12.6 12.6 0 0 1 24 51.5c-7.5 0-14.5-5.6-15.2-14-.5-6.4 2.2-11 5.6-15.4.6 3.2 2.1 5.4 4.3 6.6-.9-5.4.4-10.8 2.6-15.3 1.2-2.6 2.4-5.4 2.7-10.9z"
              fill={`url(#${id}-o)`}
              className={styles.outerPath}
            />
          </g>
          <g className={styles.inner}>
            <path
              d="M24.6 22.5c.8 4.6 4.6 7 6.4 11.4 2.1 5.1.5 10.6-3.1 13.2A7.6 7.6 0 0 1 24 48.4c-4.4 0-8-3.3-8.2-8-.2-3.8 1.7-6.6 3.8-8.8.3 2 1.2 3.3 2.5 4-.4-3.6.7-6.4 1.6-8.6.6-1.4.8-2.8.9-4.5z"
              fill={`url(#${id}-i)`}
            />
            <ellipse cx="24" cy="43" rx="3.4" ry="4.2" className={styles.core} />
          </g>
        </svg>
        {EMBERS.map((e, i) => (
          <span key={i} className={styles.ember} style={{ ['--ex' as string]: `${e.x}px`, ['--ed' as string]: `${e.d}ms`, ['--es' as string]: e.s }} />
        ))}
      </span>
      {showNumber ? (
        <span className={styles.num}>
          <RollingNumber from={before} to={days} play={playing} delayMs={delayMs + 300} />
        </span>
      ) : null}
      <span className="visually-hidden" role="status" aria-live="polite">
        {announce}
      </span>
    </span>
  );
}
