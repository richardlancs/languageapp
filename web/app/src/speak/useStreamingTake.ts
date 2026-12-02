import { useCallback, useEffect, useRef, useState } from 'react';
import { api, call } from '../api/client';
import type { FeedbackTip, FreeSpeechResult, FreeSpeechTask } from '../api/types';
import type { RealtimeSender } from '../attempts/realtime';
import { quotaOf, type QuotaDetail } from '../billing/QuotaWall';
import { pickMimeType } from '../recorder/mime';
import { browserRecorderDeps, type RecorderDeps, type RecorderErrorCode } from '../recorder/recorder';
import { useRecorder } from '../recorder/useRecorder';
import { FREE_SPEECH_MAX_MS, STREAM_SLICE_MS } from './freeSpeech';
import { AudioStream, codecFor } from './stream';

export type TakePhase =
  | { kind: 'idle' }
  | { kind: 'connecting' }
  | { kind: 'recording' }
  | { kind: 'finishing' }
  | { kind: 'done'; result: FreeSpeechResult; feedback: FeedbackTip[]; attemptId: string }
  | { kind: 'error'; code: string; detail: string | null; /** Daily-limit data of a `quota_exceeded` error. */ quota?: QuotaDetail | null; /** Failed attempts to use the live socket in a row. */ failures?: number };

/** Offline when the browser says so; otherwise the live socket itself is the problem. */
export function socketFailureCode(): 'network' | 'realtime_unavailable' {
  return typeof navigator !== 'undefined' && navigator.onLine === false ? 'network' : 'realtime_unavailable';
}

/** After this many failed attempts to use the live socket in a row, "Try again" is no longer offered. */
export const MAX_SOCKET_FAILURES = 2;

/** How long to wait for `free_speech.result` after end of speech before asking the REST API. */
export const RESULT_WAIT_MS = 15_000;

export interface StreamTarget {
  task: FreeSpeechTask;
  itemId: string | null;
  conversationId: string | null;
  /** For conversation turns: from POST /v1/conversations/{id}/turns (audio: null). */
  attemptId?: () => Promise<string | null>;
}

export interface StreamingTakeOptions {
  /** Keep the mic open between takes (a conversation's turns); `closeMic()` releases it. */
  keepMicOpen?: boolean;
  /** Recorder dependencies (tests); the browser's by default. */
  recorderDeps?: RecorderDeps;
}

/**
 * One streamed spoken answer: 60 s recorder (no auto-stop on silence, people pause to think),
 * audio sent over /v1/ws as it is recorded, live `stream.partial` transcript, then the final result.
 *
 * The mic opens on the tap, while the socket and the attempt are still being set up: people start
 * talking as soon as they press Record, and waiting would cut off their first words. Audio recorded
 * before the stream is ready waits in `pending` and is sent first, in order.
 */
export function useStreamingTake(realtime: () => RealtimeSender | null, maxMs = FREE_SPEECH_MAX_MS, opts: StreamingTakeOptions = {}) {
  const streamRef = useRef<AudioStream | null>(null);
  /** Chunks recorded before the stream was ready. */
  const pending = useRef<Blob[]>([]);
  const [deps] = useState(() => ({
    ...(opts.recorderDeps ?? browserRecorderDeps()),
    maxMs,
    timesliceMs: STREAM_SLICE_MS,
    autoStopOnSilence: false,
    keepMicOpen: opts.keepMicOpen === true,
    onChunk: (b: Blob) => {
      const s = streamRef.current;
      if (s) void s.push(b);
      else pending.current.push(b);
    },
  }));
  const { recorder, state } = useRecorder(deps);
  const [phase, setPhaseState] = useState<TakePhase>({ kind: 'idle' });
  const [partial, setPartial] = useState<FreeSpeechResult | null>(null);
  const timer = useRef<number | null>(null);
  const socketFailures = useRef(0);
  /** Bumped by every start() and cancel(): a setup that finds it changed was overtaken and stops. */
  const takeSeq = useRef(0);
  /** The learner pressed Stop before the stream was ready: end it as soon as it is. */
  const stoppedEarly = useRef(false);
  /** The mic failed while the stream was being set up: reported once setup is done. */
  const micError = useRef<RecorderErrorCode | null>(null);

  // The recorder subscription reads the phase synchronously, so keep a ref in step with every change.
  const phaseRef = useRef(phase.kind);
  const setPhase = useCallback((p: TakePhase) => {
    phaseRef.current = p.kind;
    setPhaseState(p);
  }, []);

  const clearTimer = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
  };

  useEffect(
    () => () => {
      clearTimer();
      streamRef.current?.cancel();
    },
    [],
  );

  /** End of speech: send the rest and `stream.end`, then wait for the result (REST after RESULT_WAIT_MS). */
  const finish = useCallback(
    (s: AudioStream) => {
      if (!realtime()?.isOpen) {
        // The socket dropped mid-take: nothing can come back, so say so now instead of waiting.
        s.cancel();
        socketFailures.current += 1;
        setPhase({ kind: 'error', code: socketFailureCode(), detail: null, failures: socketFailures.current });
        return;
      }
      setPhase({ kind: 'finishing' });
      void s.end();
      timer.current = window.setTimeout(async () => {
        const id = s.attemptId;
        s.close();
        if (id) {
          try {
            const r = await call(api.GET('/v1/attempts/{attempt_id}/free-speech', { params: { path: { attempt_id: id } } }));
            setPhase({ kind: 'done', result: r, feedback: [], attemptId: id });
            return;
          } catch {
            // fall through to the timeout copy
          }
        }
        setPhase({ kind: 'error', code: 'scoring_timeout', detail: null });
      }, RESULT_WAIT_MS);
    },
    [realtime, setPhase],
  );

  const start = useCallback(
    async (target: StreamTarget) => {
      clearTimer();
      streamRef.current?.cancel();
      streamRef.current = null;
      pending.current = [];
      stoppedEarly.current = false;
      micError.current = null;
      const seq = ++takeSeq.current;
      const current = () => seq === takeSeq.current;
      setPartial(null);
      setPhase({ kind: 'connecting' });
      // Record from the tap; the socket and the attempt are set up meanwhile.
      const mic = recorder.start();
      /** Setup failed: drop what was recorded and show `next`. */
      const abort = (next: TakePhase) => {
        recorder.reset();
        pending.current = [];
        setPhase(next);
      };
      const rt = realtime();
      if (socketFailures.current > 0) rt?.reconnect?.();
      if (!rt || !(await rt.whenOpen(4_000))) {
        if (!current()) return;
        socketFailures.current += 1;
        abort({ kind: 'error', code: socketFailureCode(), detail: null, failures: socketFailures.current });
        return;
      }
      if (!current()) return;
      let attemptId: string | null = null;
      try {
        attemptId = target.attemptId ? await target.attemptId() : null;
      } catch (e) {
        if (current()) abort({ kind: 'error', code: (e as { code?: string }).code ?? 'internal', detail: null, quota: quotaOf(e) });
        return;
      }
      if (!current()) return;
      if (micError.current) {
        // Denied, no mic, or too short: nothing to stream; the recorder keeps its error state.
        pending.current = [];
        setPhase({ kind: 'error', code: micError.current, detail: null });
        return;
      }
      const MR = deps.MediaRecorder;
      const mime = MR ? pickMimeType((t) => MR.isTypeSupported(t)) : '';
      const s = new AudioStream(
        rt,
        { task: target.task, itemId: target.itemId, conversationId: target.conversationId, attemptId, codec: codecFor(mime), chunkMs: STREAM_SLICE_MS },
        {
          onPartial: (r) => setPartial(r),
          onResult: (r, fb, id) => {
            clearTimer();
            setPartial(r);
            setPhase({ kind: 'done', result: r, feedback: fb, attemptId: id });
          },
          onError: (code, detail) => {
            clearTimer();
            recorder.reset();
            setPhase({ kind: 'error', code, detail });
          },
        },
      );
      if (!s.start()) {
        socketFailures.current += 1;
        abort({ kind: 'error', code: socketFailureCode(), detail: null, failures: socketFailures.current });
        return;
      }
      socketFailures.current = 0;
      // Send what was recorded while connecting, then the rest as it comes. This block is
      // synchronous, so no recorder chunk can slip in between.
      const early = pending.current;
      pending.current = [];
      streamRef.current = s;
      for (const b of early) void s.push(b);
      setPhase({ kind: 'recording' });
      if (stoppedEarly.current) finish(s);
      await mic;
    },
    [realtime, recorder, deps, finish, setPhase],
  );

  // Recorder finished or failed: end or cancel the stream (a subscription, not render-time state).
  useEffect(
    () =>
      recorder.subscribe((rs) => {
        if (rs.kind === 'recorded') {
          const s = streamRef.current;
          if (phaseRef.current === 'recording' && s) finish(s);
          else if (phaseRef.current === 'connecting') stoppedEarly.current = true;
        } else if (rs.kind === 'error') {
          if (phaseRef.current === 'connecting') {
            micError.current = rs.code;
          } else if (phaseRef.current === 'recording') {
            streamRef.current?.cancel();
            setPhase({ kind: 'error', code: rs.code, detail: null });
          }
        }
      }),
    [recorder, finish, setPhase],
  );

  const stop = useCallback(() => recorder.stop('user'), [recorder]);
  const cancel = useCallback(() => {
    clearTimer();
    takeSeq.current += 1;
    streamRef.current?.cancel();
    streamRef.current = null;
    pending.current = [];
    recorder.reset();
    setPartial(null);
    setPhase({ kind: 'idle' });
  }, [recorder, setPhase]);
  /** Releases a mic kept open with `keepMicOpen` (the conversation is over). */
  const closeMic = useCallback(() => recorder.closeMic(), [recorder]);

  /** False once the live socket has failed repeatedly: offer a way out instead of another retry. */
  const canRetry = !(phase.kind === 'error' && phase.code === 'realtime_unavailable' && (phase.failures ?? 0) >= MAX_SOCKET_FAILURES);

  return { state, phase, partial, canRetry, start, stop, cancel, closeMic, recorder };
}
