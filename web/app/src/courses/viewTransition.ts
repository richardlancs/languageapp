import { flushSync } from 'react-dom';
import { prefersReducedMotion } from '../streak/StreakFlame';

/** Shared element name: the lesson-complete bar becomes the next lesson's progress bar. */
export const LESSON_BAR_VT = 'lesson-bar';

type DocWithVT = Document & { startViewTransition?: (cb: () => void) => { finished: Promise<void> } };

/**
 * Runs a navigation inside a View Transition when the browser has one (Chrome, Safari 18+) and
 * motion is allowed; otherwise just runs it. `flushSync` makes React paint the new route inside
 * the transition callback, so the browser snapshots the right "after" state.
 */
export function withViewTransition(update: () => void) {
  const doc = document as DocWithVT;
  if (!doc.startViewTransition || prefersReducedMotion()) {
    update();
    return;
  }
  doc.startViewTransition(() => flushSync(update));
}
