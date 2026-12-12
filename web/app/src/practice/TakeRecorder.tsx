import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError } from '../api/client';
import { errorCopy } from '../api/errorCopy';
import type { AttemptStatus, Item } from '../api/types';
import type { RealtimeLike } from '../attempts/realtime';
import { getAttempt, uploadAttempt } from '../attempts/submit';
import { AttemptFailedError, waitForResult, type AttemptOutcome } from '../attempts/watch';
import { QuotaWall, TakesLeft, quotaOf, type QuotaDetail } from '../billing/QuotaWall';
import { ErrorNotice } from '../components/ui';
import { StageProgress } from './StageProgress';
import { uploadTypeFor } from '../recorder/mime';
import { RecordButton } from '../recorder/RecordButton';
import { useRecorder } from '../recorder/useRecorder';
import { Waveform } from '../recorder/Waveform';
import { useT } from '../i18n/useT';
import { useRetryWhenOnline } from '../offline/useRetryWhenOnline';

type Submit =
  | { kind: 'idle' }
  | { kind: 'uploading' }
  | { kind: 'scoring'; status: AttemptStatus | null }
  | { kind: 'error'; code: string; quota: QuotaDetail | null };

export interface TakeRecorderProps {
  item: Item;
  /** Engine session or placement the attempt belongs to. */
  sessionId?: string | null;
  /** The screen's /v1/ws connection (see useRealtime). */
  realtime: () => RealtimeLike | null;
  onScored: (attemptId: string, outcome: AttemptOutcome, recording: Blob) => void;
  /** Hint under the button. */
  hint?: string;
  /** False where takes do not use the daily allowance (placement): no "takes left" line. */
  countsQuota?: boolean;
}

/**
 * Record button, level waveform, upload and scoring wait for one item. A finished take is sent
 * straight away; Space toggles recording when focus is not on another control.
 */
export function TakeRecorder({ item, sessionId = null, realtime, onScored, hint, countsQuota = true }: TakeRecorderProps) {
  const { t } = useT();
  const [submit, setSubmit] = useState<Submit>({ kind: 'idle' });
  const { recorder, state } = useRecorder();
  const abort = useRef<AbortController | null>(null);
  const [takes, setTakes] = useState(0);
  const [lastTake, setLastTake] = useState<{ blob: Blob; mimeType: string } | null>(null);
  const itemId = item.id;

  useEffect(() => () => abort.current?.abort(), []);

  const send = useCallback(
    async (blob: Blob, mimeType: string) => {
      abort.current?.abort();
      const ac = new AbortController();
      abort.current = ac;
      setLastTake({ blob, mimeType });
      setSubmit({ kind: 'uploading' });
      try {
        const type = uploadTypeFor(mimeType);
        if (!type) {
          setSubmit({ kind: 'error', code: 'unsupported_media_type', quota: null });
          return;
        }
        const created = await uploadAttempt(itemId, blob, type, { sessionId });
        if (ac.signal.aborted) return;
        setSubmit({ kind: 'scoring', status: created.status });
        const outcome = await waitForResult(created.attempt_id, {
          realtime: realtime(),
          getAttempt,
          signal: ac.signal,
          onStatus: (status) => setSubmit((s) => (s.kind === 'scoring' ? { kind: 'scoring', status } : s)),
        });
        setSubmit({ kind: 'idle' });
        setTakes((n) => n + 1);
        onScored(created.attempt_id, outcome, blob);
      } catch (e) {
        if (ac.signal.aborted) return;
        setTakes((n) => n + 1);
        // The wording always comes from the catalog; the server's English detail is not shown.
        if (e instanceof AttemptFailedError) setSubmit({ kind: 'error', code: e.failure.code, quota: null });
        else if (e instanceof ApiError) setSubmit({ kind: 'error', code: e.code, quota: quotaOf(e) });
        else setSubmit({ kind: 'error', code: 'audio_undecodable', quota: null });
      }
    },
    [itemId, sessionId, realtime, onScored],
  );

  useEffect(
    () =>
      recorder.subscribe((s) => {
        // Latency marker: stop -> results on screen (read by the real-stack e2e test).
        if (s.kind === 'stopping') performance.mark?.('cs:stop');
        if (s.kind !== 'recorded') return;
        const { blob, mimeType } = s.recording;
        queueMicrotask(() => {
          recorder.reset();
          void send(blob, mimeType);
        });
      }),
    [recorder, send],
  );

  const busy = submit.kind === 'uploading' || submit.kind === 'scoring';
  const start = useCallback(() => {
    setSubmit({ kind: 'idle' });
    void recorder.start();
  }, [recorder]);
  const stop = useCallback(() => recorder.stop('user'), [recorder]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== ' ' || e.repeat) return;
      const el = e.target as HTMLElement | null;
      if (el && el !== document.body && el.closest('button, a, input, select, textarea, [role="switch"]')) return;
      e.preventDefault();
      if (recorder.getState().kind === 'recording') stop();
      else if (!busy) start();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [recorder, start, stop, busy]);

  const errorCode = state.kind === 'error' ? state.code : submit.kind === 'error' ? submit.code : null;
  // Server-side hiccups can resend the same take; audio problems need a new recording.
  const resend = submit.kind === 'error' && errorCopy(submit.code).action === 'retry' ? lastTake : null;
  // A take stopped by a lost connection goes out by itself when the browser is back online.
  useRetryWhenOnline(!!resend && submit.kind === 'error' && submit.code === 'network', () => resend && void send(resend.blob, resend.mimeType));

  return (
    <>
      <RecordButton state={state} busy={busy} onStart={start} onStop={stop} />
      {/* The level slot is always there (flat when idle), so nothing jumps when recording starts. */}
      <Waveform analyser={recorder.analyser} active={state.kind === 'recording'} />
      <p className="muted center" style={{ marginTop: 'var(--space-3)' }}>
        {hint ?? t('practice.take.hint', { max: 30 })}
      </p>
      {countsQuota ? <TakesLeft refreshKey={takes} /> : null}

      <div aria-live="polite">
        {busy ? (
          <div className="card" aria-busy="true">
            <StageProgress stage={submit.kind === 'uploading' ? 'sending' : 'listening'} />
            <div className="row" style={{ marginTop: 12, justifyContent: 'center' }} aria-hidden="true">
              {item.text.split(/\s+/).map((w, i) => (
                <span key={i} className="skeleton" style={{ padding: '4px 12px', fontSize: 'var(--font-size-lg)' }}>
                  {w}
                </span>
              ))}
            </div>
          </div>
        ) : null}
      </div>
      {errorCode === 'quota_exceeded' ? (
        <QuotaWall quota={submit.kind === 'error' ? submit.quota : null} />
      ) : errorCode ? (
        <ErrorNotice
          code={errorCode}
          onRetry={resend ? () => void send(resend.blob, resend.mimeType) : start}
          retryLabel={resend ? t('practice.take.sendAgain') : t('common.recordAgain')}
        />
      ) : null}
    </>
  );
}
