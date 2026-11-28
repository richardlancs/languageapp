import type { Attempt, AttemptFailure, AttemptStatus, FeedbackTip, ScoringResult, WsServerMessage } from '../api/types';
import type { RealtimeLike } from './realtime';

export interface AttemptOutcome {
  result: ScoringResult;
  feedback: FeedbackTip[];
}

export class AttemptFailedError extends Error {
  readonly failure: AttemptFailure;
  constructor(failure: AttemptFailure) {
    super(failure.detail);
    this.name = 'AttemptFailedError';
    this.failure = failure;
  }
}

export interface WatchOptions {
  realtime: RealtimeLike | null;
  getAttempt: (id: string) => Promise<Attempt>;
  onStatus?: (s: AttemptStatus) => void;
  /** Start polling this long after upload if the WebSocket has not delivered (immediately if it is closed). */
  pollDelayMs?: number;
  pollIntervalMs?: number;
  timeoutMs?: number;
  signal?: AbortSignal;
}

/**
 * Wait for `attempt.result` on the WebSocket, with GET /v1/attempts/{id} polling as the fallback.
 * Resolves with the result, rejects with AttemptFailedError (failed, or timed out as scoring_timeout).
 */
export function waitForResult(attemptId: string, opts: WatchOptions): Promise<AttemptOutcome> {
  const { realtime, getAttempt, onStatus, pollDelayMs = 2500, pollIntervalMs = 1500, timeoutMs = 30_000, signal } = opts;
  return new Promise<AttemptOutcome>((resolve, reject) => {
    let done = false;
    const timers: ReturnType<typeof setTimeout>[] = [];
    let unsubscribe: () => void = () => undefined;

    const finish = (fn: () => void) => {
      if (done) return;
      done = true;
      timers.forEach((t) => clearTimeout(t));
      unsubscribe();
      signal?.removeEventListener('abort', onAbort);
      fn();
    };
    const onAbort = () => finish(() => reject(new DOMException('Aborted', 'AbortError')));
    signal?.addEventListener('abort', onAbort);

    const handle = (m: WsServerMessage) => {
      if (m.type === 'attempt.result' && m.payload.attempt_id === attemptId) {
        finish(() => resolve({ result: m.payload.result, feedback: m.payload.feedback }));
      } else if (m.type === 'attempt.status' && m.payload.attempt_id === attemptId) {
        onStatus?.(m.payload.status);
        const failure = m.payload.failure;
        if (m.payload.status === 'failed') {
          finish(() => reject(new AttemptFailedError(failure ?? { code: 'internal', detail: 'Scoring failed.', retryable: true })));
        }
      }
    };

    if (realtime) {
      unsubscribe = realtime.subscribe(handle);
      for (const m of realtime.recent()) handle(m);
    }

    const poll = async () => {
      if (done) return;
      try {
        const a = await getAttempt(attemptId);
        if (done) return;
        onStatus?.(a.status);
        if (a.status === 'scored' && a.result) {
          const result = a.result;
          finish(() => resolve({ result, feedback: a.feedback }));
          return;
        }
        if (a.status === 'failed') {
          const failure = a.failure ?? { code: 'internal', detail: 'Scoring failed.', retryable: true };
          finish(() => reject(new AttemptFailedError(failure)));
          return;
        }
      } catch {
        // transient; keep polling until the timeout
      }
      if (!done) timers.push(setTimeout(poll, pollIntervalMs));
    };

    timers.push(setTimeout(poll, realtime?.isOpen ? pollDelayMs : 0));
    timers.push(
      setTimeout(
        () => finish(() => reject(new AttemptFailedError({ code: 'scoring_timeout', detail: 'Scoring took too long.', retryable: true }))),
        timeoutMs,
      ),
    );
  });
}
