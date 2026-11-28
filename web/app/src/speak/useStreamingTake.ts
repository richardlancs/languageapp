import { useCallback, useEffect, useRef, useState } from 'react';
import { api, call } from '../api/client';
import type { FeedbackTip, FreeSpeechResult, FreeSpeechTask } from '../api/types';
import type { RealtimeSender } from '../attempts/realtime';
import { pickMimeType } from '../recorder/mime';
import { browserRecorderDeps } from '../recorder/recorder';
import { useRecorder } from '../recorder/useRecorder';
import { FREE_SPEECH_MAX_MS, STREAM_SLICE_MS } from './freeSpeech';
import { AudioStream, codecFor } from './stream';

export type TakePhase =
  | { kind: 'idle' }
  | { kind: 'connecting' }
  | { kind: 'recording' }
  | { kind: 'finishing' }
  | { kind: 'done'; result: FreeSpeechResult; feedback: FeedbackTip[]; attemptId: string }
  | { kind: 'error'; code: string; detail: string | null };

/** How long to wait for `free_speech.result` after end of speech before asking the REST API. */
export const RESULT_WAIT_MS = 15_000;

export interface StreamTarget {
  task: FreeSpeechTask;
  itemId: string | null;
  conversationId: string | null;
  /** For conversation turns: from POST /v1/conversations/{id}/turns (audio: null). */
  attemptId?: () => Promise<string | null>;
}

/**
 * One streamed spoken answer: 60 s recorder (no auto-stop on silence, people pause to think),
 * audio sent over /v1/ws as it is recorded, live `stream.partial` transcript, then the final result.
 */
export function useStreamingTake(realtime: () => RealtimeSender | null, maxMs = FREE_SPEECH_MAX_MS) {
  const streamRef = useRef<AudioStream | null>(null);
  const [deps] = useState(() => ({
    ...browserRecorderDeps(),
    maxMs,
    timesliceMs: STREAM_SLICE_MS,
    autoStopOnSilence: false,
    onChunk: (b: Blob) => void streamRef.current?.push(b),
  }));
  const { recorder, state } = useRecorder(deps);
  const [phase, setPhase] = useState<TakePhase>({ kind: 'idle' });
  const [partial, setPartial] = useState<FreeSpeechResult | null>(null);
  const timer = useRef<number | null>(null);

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

  const start = useCallback(
    async (target: StreamTarget) => {
      clearTimer();
      streamRef.current?.cancel();
      setPartial(null);
      setPhase({ kind: 'connecting' });
      const rt = realtime();
      if (!rt || !(await rt.whenOpen(4_000))) {
        setPhase({ kind: 'error', code: 'network', detail: null });
        return;
      }
      let attemptId: string | null = null;
      try {
        attemptId = target.attemptId ? await target.attemptId() : null;
      } catch (e) {
        setPhase({ kind: 'error', code: (e as { code?: string }).code ?? 'internal', detail: null });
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
      streamRef.current = s;
      if (!s.start()) {
        setPhase({ kind: 'error', code: 'network', detail: null });
        return;
      }
      setPhase({ kind: 'recording' });
      await recorder.start();
    },
    [realtime, recorder, deps],
  );

  // Recorder finished or failed: end or cancel the stream (a subscription, not render-time state).
  const phaseRef = useRef(phase.kind);
  useEffect(() => {
    phaseRef.current = phase.kind;
  }, [phase.kind]);
  useEffect(
    () =>
      recorder.subscribe((rs) => {
        const s = streamRef.current;
        if (!s) return;
        if (rs.kind === 'recorded' && phaseRef.current === 'recording') {
          phaseRef.current = 'finishing';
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
        } else if (rs.kind === 'error' && (phaseRef.current === 'recording' || phaseRef.current === 'connecting')) {
          s.cancel();
          setPhase({ kind: 'error', code: rs.code, detail: null });
        }
      }),
    [recorder],
  );

  const stop = useCallback(() => recorder.stop('user'), [recorder]);
  const cancel = useCallback(() => {
    clearTimer();
    streamRef.current?.cancel();
    streamRef.current = null;
    recorder.reset();
    setPartial(null);
    setPhase({ kind: 'idle' });
  }, [recorder]);

  return { state, phase, partial, start, stop, cancel, recorder };
}
