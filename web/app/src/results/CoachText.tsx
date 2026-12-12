import { useContext, useEffect, useState } from 'react';
import { ApiError, api, call } from '../api/client';
import type { CoachMessage, WsServerMessage } from '../api/types';
import type { RealtimeLike } from '../attempts/realtime';
import { useT } from '../i18n/useT';
import { Icon } from '../components/Icon';
import { AdviceContext } from './advice';

/** GET /v1/attempts/{id}/coach; `null` while the coach is still writing (404). */
export async function fetchCoach(attemptId: string): Promise<CoachMessage | null> {
  try {
    return await call(api.GET('/v1/attempts/{attempt_id}/coach', { params: { path: { attempt_id: attemptId } } }));
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) return null;
    throw e;
  }
}

export interface CoachTextProps {
  attemptId: string;
  /** The screen's /v1/ws connection, if any. Without one the text is fetched. */
  realtime?: () => RealtimeLike | null;
  fetch?: (attemptId: string) => Promise<CoachMessage | null>;
  /** Start fetching this long after mount when the socket delivered nothing (0 without a socket). */
  pollDelayMs?: number;
  pollIntervalMs?: number;
  maxPolls?: number;
}

type CoachState =
  | { kind: 'waiting' }
  | { kind: 'streaming'; text: string }
  | { kind: 'done'; text: string }
  | { kind: 'none' };

/** With no new chunk for this long, the streamed text is treated as final (no caret left behind). */
export const STREAM_IDLE_MS = 2500;

/** Join `coach.delta` chunks in `seq` order. */
export function joinDeltas(parts: Map<number, string>): string {
  return [...parts.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([, t]) => t)
    .join('');
}

/**
 * Coach text under the results. It streams in after the scores (`coach.delta`, then `coach.done`)
 * and never holds them up. Falls back to GET /v1/attempts/{id}/coach; shows nothing when the coach
 * is off. Screen readers hear the final text once, not each chunk.
 */
export function CoachText({ attemptId, realtime, fetch = fetchCoach, pollDelayMs = 3000, pollIntervalMs = 1500, maxPolls = 8 }: CoachTextProps) {
  const { t } = useT();
  const [state, setState] = useState<CoachState>({ kind: 'waiting' });
  const { tip, report } = useContext(AdviceContext);

  useEffect(() => {
    let finished = false;
    const parts = new Map<number, string>();
    const timers: ReturnType<typeof setTimeout>[] = [];
    const rt = realtime?.() ?? null;

    let idle: ReturnType<typeof setTimeout> | undefined;
    const finish = (text: string) => {
      if (finished) return;
      finished = true;
      clearTimeout(idle);
      timers.forEach(clearTimeout);
      setState({ kind: 'done', text });
    };
    const onMessage = (m: WsServerMessage) => {
      if (finished) return;
      if (m.type === 'coach.delta' && m.payload.attempt_id === attemptId) {
        parts.set(m.payload.seq, m.payload.text_delta);
        if (m.payload.done) {
          finish(joinDeltas(parts));
          return;
        }
        setState({ kind: 'streaming', text: joinDeltas(parts) });
        // The stream went quiet: show what arrived as final, without the typing caret.
        clearTimeout(idle);
        idle = setTimeout(() => !finished && finish(joinDeltas(parts)), STREAM_IDLE_MS);
      } else if (m.type === 'coach.done' && m.payload.attempt_id === attemptId) {
        finish(m.payload.text);
      }
    };
    const unsubscribe = rt ? rt.subscribe(onMessage) : () => undefined;
    if (rt) for (const m of rt.recent()) onMessage(m);

    let polls = 0;
    const poll = async () => {
      if (finished) return;
      polls++;
      try {
        const msg = await fetch(attemptId);
        if (msg) {
          finish(msg.text);
          return;
        }
      } catch {
        // transient; try again
      }
      if (finished) return;
      if (polls < maxPolls) timers.push(setTimeout(poll, pollIntervalMs));
      else if (parts.size === 0) {
        finished = true;
        setState({ kind: 'none' });
      } else finish(joinDeltas(parts));
    };
    timers.push(setTimeout(poll, rt?.isOpen ? pollDelayMs : 0));

    return () => {
      finished = true;
      timers.forEach(clearTimeout);
      clearTimeout(idle);
      unsubscribe();
    };
  }, [attemptId, realtime, fetch, pollDelayMs, pollIntervalMs, maxPolls]);

  const finalText = state.kind === 'done' ? state.text : null;
  useEffect(() => {
    report(finalText);
  }, [finalText, report]);

  // Until the coach has written (or when it is off) the card shows the top template tip, so
  // there is one advice card and it is never empty (FIX-007).
  const shown = state.kind === 'streaming' || state.kind === 'done' ? state.text : tip;
  if (!shown && state.kind === 'none') return null;
  const streaming = state.kind === 'streaming';
  return (
    <section className="card coach" aria-labelledby={`coach-h-${attemptId}`} aria-busy={state.kind === 'waiting' || streaming} data-state={state.kind} style={{ marginTop: 16 }}>
      <h2 id={`coach-h-${attemptId}`} style={{ margin: '0 0 8px', fontSize: 'var(--font-size-md)' }}>
        <Icon name="coach" /> {t('coach.title')}
      </h2>
      {/* Measured vs interpreted: the sound marks are the measurement; this note interprets them. */}
      {state.kind === 'streaming' || state.kind === 'done' ? <p className="caption" style={{ margin: '0 0 var(--space-2)' }}>{t('coach.basis')}</p> : null}
      {shown ? (
        <p style={{ margin: 0 }} data-testid="coach-text">
          {shown}
          {streaming ? <span className="coach-caret" aria-hidden="true" /> : null}
        </p>
      ) : (
        <p className="muted" style={{ margin: 0 }}>
          {t('coach.writing')}
        </p>
      )}
      <div className="visually-hidden" role="status">
        {state.kind === 'done' ? t('coach.announce', { text: state.text }) : ''}
      </div>
    </section>
  );
}
