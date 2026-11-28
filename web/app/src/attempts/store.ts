import type { AttemptOutcome } from './watch';

export interface StoredAttempt {
  itemId: string;
  outcome: AttemptOutcome;
  /** The learner's own recording, kept in memory only (never persisted in the browser). */
  recording: Blob | null;
}

const attempts = new Map<string, StoredAttempt>();

export const attemptStore = {
  put(id: string, a: StoredAttempt) {
    attempts.set(id, a);
    // keep memory bounded
    if (attempts.size > 20) attempts.delete(attempts.keys().next().value as string);
  },
  get: (id: string) => attempts.get(id),
};
