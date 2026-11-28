import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { api, call, toApiError, ApiError } from '../api/client';
import type { Accent, AttemptStatus, Item } from '../api/types';
import { attemptStore } from '../attempts/store';
import { Realtime } from '../attempts/realtime';
import { getAttempt, uploadAttempt } from '../attempts/submit';
import { AttemptFailedError, waitForResult } from '../attempts/watch';
import { useAuth } from '../auth/AuthContext';
import { errorCopy } from '../api/errorCopy';
import { ErrorNotice, Spinner } from '../components/ui';
import { uploadTypeFor } from '../recorder/mime';
import { RecordButton } from '../recorder/RecordButton';
import { useRecorder } from '../recorder/useRecorder';
import { Waveform } from '../recorder/Waveform';
import { ClipPlayer } from '../results/playback';
import { KIND_LABEL, phonesHint, skillLabel } from './kinds';

type Submit =
  | { kind: 'idle' }
  | { kind: 'uploading' }
  | { kind: 'scoring'; status: AttemptStatus | null }
  | { kind: 'error'; code: string; detail: string | null };

export function ReferencePlayer({ item, accent, onAccent }: { item: Item; accent: Accent; onAccent: (a: Accent) => void }) {
  const [player] = useState(() => new ClipPlayer());
  const [msg, setMsg] = useState<string | null>(null);
  useEffect(() => () => player.close(), [player]);
  const accents = [...new Set(item.reference_audio.map((r) => r.accent))];
  const ref = item.reference_audio.find((r) => r.accent === accent) ?? item.reference_audio[0];

  const play = async (rate: number) => {
    setMsg(null);
    if (!ref) return;
    try {
      await player.playUrl(ref.url, rate);
    } catch {
      setMsg("The example recording isn't available right now. You can still record.");
    }
  };

  return (
    <div className="stack" style={{ justifyItems: 'center' }}>
      <div className="row" style={{ justifyContent: 'center' }}>
        <button type="button" className="btn" onClick={() => play(1)} disabled={!ref}>
          <span aria-hidden="true">▶</span> Listen
        </button>
        <button type="button" className="btn" onClick={() => play(0.75)} disabled={!ref}>
          <span aria-hidden="true">🐢</span> Slow
        </button>
        {accents.length > 1 ? (
          <div className="row" role="group" aria-label="Example accent" style={{ gap: 4 }}>
            {(['us', 'uk'] as const)
              .filter((a) => accents.includes(a))
              .map((a) => (
                <button key={a} type="button" className="btn small" aria-pressed={accent === a} onClick={() => onAccent(a)}>
                  {a.toUpperCase()}
                </button>
              ))}
          </div>
        ) : null}
      </div>
      {!ref ? <p className="muted">No example recording for this one yet.</p> : null}
      {msg ? (
        <p className="muted" role="status">
          {msg}
        </p>
      ) : null}
    </div>
  );
}

export function Drill() {
  const { itemId = '' } = useParams();
  const nav = useNavigate();
  const { me } = useAuth();
  const [loaded, setLoaded] = useState<{ id: string; item: Item | null; error: string | null } | null>(null);
  const item = loaded?.id === itemId ? loaded.item : null;
  const loadError = loaded?.id === itemId ? loaded.error : null;
  const [showSounds, setShowSounds] = useState(true);
  const [accent, setAccent] = useState<Accent>(me?.target_accent ?? 'us');
  const [submit, setSubmit] = useState<Submit>({ kind: 'idle' });
  const { recorder, state } = useRecorder();
  const realtime = useRef<Realtime | null>(null);
  const abort = useRef<AbortController | null>(null);
  const [lastTake, setLastTake] = useState<{ blob: Blob; mimeType: string } | null>(null);

  useEffect(() => {
    realtime.current = new Realtime();
    return () => {
      realtime.current?.close();
      abort.current?.abort();
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    call(api.GET('/v1/items/{item_id}', { params: { path: { item_id: itemId } } }))
      .then((it) => !cancelled && setLoaded({ id: itemId, item: it, error: null }))
      .catch((e) => !cancelled && setLoaded({ id: itemId, item: null, error: toApiError(e).code }));
    return () => {
      cancelled = true;
    };
  }, [itemId]);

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
          setSubmit({ kind: 'error', code: 'unsupported_media_type', detail: null });
          return;
        }
        const created = await uploadAttempt(itemId, blob, type);
        if (ac.signal.aborted) return;
        setSubmit({ kind: 'scoring', status: created.status });
        const outcome = await waitForResult(created.attempt_id, {
          realtime: realtime.current,
          getAttempt,
          signal: ac.signal,
          onStatus: (status) => setSubmit((s) => (s.kind === 'scoring' ? { kind: 'scoring', status } : s)),
        });
        attemptStore.put(created.attempt_id, { itemId, outcome, recording: blob });
        nav(`/practice/${itemId}/result/${created.attempt_id}`);
      } catch (e) {
        if (ac.signal.aborted) return;
        if (e instanceof AttemptFailedError) setSubmit({ kind: 'error', code: e.failure.code, detail: e.failure.detail });
        else if (e instanceof ApiError) setSubmit({ kind: 'error', code: e.code, detail: e.problem?.detail ?? null });
        else setSubmit({ kind: 'error', code: 'audio_undecodable', detail: null });
      }
    },
    [itemId, nav],
  );

  // A finished take is sent straight away.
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

  // Space toggles recording when focus is not on a control.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== ' ' || e.repeat) return;
      const t = e.target as HTMLElement | null;
      if (t && t !== document.body && t.closest('button, a, input, select, textarea, [role="switch"]')) return;
      e.preventDefault();
      if (recorder.getState().kind === 'recording') stop();
      else if (!busy) start();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [recorder, start, stop, busy]);

  if (loadError) return <ErrorNotice code={loadError} headingLevel={2} />;
  if (!item) return <Spinner label="Loading…" />;

  const focus = skillLabel(item.primary_skill);
  const errorCode = state.kind === 'error' ? state.code : submit.kind === 'error' ? submit.code : null;
  // Server-side hiccups can resend the same take; audio problems need a new recording.
  const resend = submit.kind === 'error' && errorCopy(submit.code).action === 'retry' ? lastTake : null;

  return (
    <section aria-labelledby="drill-prompt">
      <div className="row spread">
        <Link className="btn small" to="/practice" aria-label="Close drill, back to practice list">
          <span aria-hidden="true">✕</span>
        </Link>
        <span className="muted">
          {KIND_LABEL[item.type]}
          {focus ? ` · Focus: ${focus}` : ''}
        </span>
      </div>
      <h1 id="drill-prompt" lang="en" className="center" style={{ fontSize: 'var(--font-size-prompt)', margin: '32px 0 8px' }}>
        {item.text}
      </h1>
      {showSounds ? (
        <p className="center" style={{ fontFamily: 'var(--font-phonetic)', color: 'var(--color-text-muted)', margin: 0 }} aria-label={`Sounds: ${phonesHint(item, accent)}`}>
          {phonesHint(item, accent)}
        </p>
      ) : null}
      <div className="row" style={{ justifyContent: 'center', marginTop: 16 }}>
        <ReferencePlayer item={item} accent={accent} onAccent={setAccent} />
        <button type="button" className="btn" aria-pressed={showSounds} onClick={() => setShowSounds((v) => !v)}>
          Show sounds
        </button>
      </div>

      <RecordButton state={state} busy={busy} onStart={start} onStop={stop} />
      <Waveform analyser={recorder.analyser} active={state.kind === 'recording'} />
      <p className="muted center">
        Tap or press Space. Recording stops when you stop speaking (30 s max).
      </p>

      <div aria-live="polite">
        {busy ? (
          <div className="card" aria-busy="true">
            <Spinner label={submit.kind === 'uploading' ? 'Sending your recording…' : 'Listening to your recording…'} />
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
      {errorCode ? (
        <ErrorNotice
          code={errorCode}
          detail={submit.kind === 'error' ? submit.detail : null}
          onRetry={resend ? () => void send(resend.blob, resend.mimeType) : start}
          retryLabel={resend ? 'Send again' : 'Record again'}
        />
      ) : null}
    </section>
  );
}
