/** Lesson and course progress maths (pure, unit-tested). */

export const clamp01 = (x: number) => (Number.isFinite(x) ? Math.max(0, Math.min(1, x)) : 0);

/**
 * Share of a lesson done. `stepsDone` is the server's count of answered (scored or skipped)
 * items; `scoredNow` adds the item whose result is on screen but not yet counted, so the bar
 * moves the moment a take is scored.
 */
export function lessonFraction(stepsDone: number, itemCount: number, scoredNow = false): number {
  if (itemCount <= 0) return 0;
  return clamp01((stepsDone + (scoredNow ? 1 : 0)) / itemCount);
}

/** The item on screen, 1-based ("3 of 8"), never past the last one. */
export function lessonStep(stepsDone: number, itemCount: number): number {
  return Math.max(1, Math.min(itemCount, stepsDone + 1));
}

/** Whole percent, never shown as 0 once something is done (goal gradient). */
export function percent(p: number): number {
  const v = Math.round(clamp01(p) * 100);
  return v === 0 && p > 0 ? 1 : v;
}

export interface BarFrame {
  offset: number;
  value: number;
}

/**
 * Keyframes for the big course bar: ease out past the target by a small overshoot, then settle.
 * The overshoot is a quarter of the gain, at most 4 points, and never past 100 %.
 * Never moves backward: a lower `to` holds at `from`.
 */
export function settleFrames(from: number, to: number): BarFrame[] {
  const a = clamp01(from);
  const b = Math.max(a, clamp01(to));
  const over = Math.min(0.04, (b - a) * 0.25, 1 - b);
  if (over <= 0.001) return [
    { offset: 0, value: a },
    { offset: 1, value: b },
  ];
  return [
    { offset: 0, value: a },
    { offset: 0.72, value: b + over },
    { offset: 1, value: b },
  ];
}

/** Cubic ease-out, for numbers that follow the bar. */
export const easeOutCubic = (k: number) => 1 - (1 - clamp01(k)) ** 3;

/** Value of the counting percentage at time `ms` into a `duration` tween. */
export function tweenAt(from: number, to: number, ms: number, duration: number): number {
  if (duration <= 0) return to;
  return from + (to - from) * easeOutCubic(ms / duration);
}
