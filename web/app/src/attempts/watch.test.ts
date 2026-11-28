import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Attempt, WsServerMessage } from '../api/types';
import { RESULT } from '../test/fixtures';
import type { RealtimeLike } from './realtime';
import { AttemptFailedError, waitForResult } from './watch';

const ID = RESULT.attempt_id;

function fakeRealtime(open = true) {
  const handlers = new Set<(m: WsServerMessage) => void>();
  const buffer: WsServerMessage[] = [];
  const rt: RealtimeLike & { emit: (m: WsServerMessage) => void } = {
    isOpen: open,
    subscribe: (fn) => (handlers.add(fn), () => handlers.delete(fn)),
    recent: () => buffer,
    emit: (m) => {
      buffer.push(m);
      handlers.forEach((h) => h(m));
    },
  };
  return rt;
}

const attempt = (over: Partial<Attempt>): Attempt => ({
  id: ID,
  item_id: 'i',
  session_id: null,
  status: 'scoring',
  created_at: '',
  updated_at: '',
  failure: null,
  result: null,
  feedback: [],
  ...over,
});

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('waitForResult', () => {
  it('resolves from attempt.result on the WebSocket', async () => {
    const rt = fakeRealtime();
    const getAttempt = vi.fn();
    const p = waitForResult(ID, { realtime: rt, getAttempt });
    rt.emit({ type: 'attempt.status', id: '1', ts: '', payload: { attempt_id: ID, status: 'scoring', failure: null } });
    rt.emit({ type: 'attempt.result', id: '2', ts: '', payload: { attempt_id: ID, result: RESULT, feedback: [] } });
    await expect(p).resolves.toMatchObject({ result: { overall_0_100: 62 } });
    expect(getAttempt).not.toHaveBeenCalled();
  });

  it('uses a result that arrived before the upload response', async () => {
    const rt = fakeRealtime();
    rt.emit({ type: 'attempt.result', id: '2', ts: '', payload: { attempt_id: ID, result: RESULT, feedback: [] } });
    await expect(waitForResult(ID, { realtime: rt, getAttempt: vi.fn() })).resolves.toBeTruthy();
  });

  it('ignores other attempts', async () => {
    const rt = fakeRealtime();
    const p = waitForResult(ID, { realtime: rt, getAttempt: vi.fn().mockResolvedValue(attempt({})), timeoutMs: 5000 });
    rt.emit({ type: 'attempt.result', id: '3', ts: '', payload: { attempt_id: 'other', result: RESULT, feedback: [] } });
    const assertion = expect(p).rejects.toMatchObject({ failure: { code: 'scoring_timeout' } });
    await vi.advanceTimersByTimeAsync(5000);
    await assertion;
  });

  it('rejects with the failure from attempt.status failed', async () => {
    const rt = fakeRealtime();
    const p = waitForResult(ID, { realtime: rt, getAttempt: vi.fn() });
    rt.emit({
      type: 'attempt.status',
      id: '4',
      ts: '',
      payload: { attempt_id: ID, status: 'failed', failure: { code: 'audio_silent', detail: 'No speech', retryable: true } },
    });
    await expect(p).rejects.toBeInstanceOf(AttemptFailedError);
    await expect(p).rejects.toMatchObject({ failure: { code: 'audio_silent' } });
  });

  it('falls back to polling GET /v1/attempts/{id} when the WebSocket is down', async () => {
    const getAttempt = vi
      .fn()
      .mockResolvedValueOnce(attempt({ status: 'scoring' }))
      .mockRejectedValueOnce(new Error('network blip'))
      .mockResolvedValue(attempt({ status: 'scored', result: RESULT }));
    const p = waitForResult(ID, { realtime: fakeRealtime(false), getAttempt, pollIntervalMs: 1000 });
    await vi.advanceTimersByTimeAsync(2100);
    await expect(p).resolves.toMatchObject({ result: { attempt_id: ID } });
    expect(getAttempt).toHaveBeenCalledTimes(3);
  });

  it('polls after a delay when the WebSocket is open but silent', async () => {
    const getAttempt = vi.fn().mockResolvedValue(attempt({ status: 'scored', result: RESULT }));
    const p = waitForResult(ID, { realtime: fakeRealtime(true), getAttempt, pollDelayMs: 2000 });
    await vi.advanceTimersByTimeAsync(1900);
    expect(getAttempt).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(200);
    await expect(p).resolves.toBeTruthy();
  });

  it('a polled failure rejects', async () => {
    const getAttempt = vi.fn().mockResolvedValue(attempt({ status: 'failed', failure: { code: 'audio_clipped', detail: 'loud', retryable: true } }));
    const p = waitForResult(ID, { realtime: null, getAttempt });
    const assertion = expect(p).rejects.toMatchObject({ failure: { code: 'audio_clipped' } });
    await vi.advanceTimersByTimeAsync(10);
    await assertion;
  });
});
