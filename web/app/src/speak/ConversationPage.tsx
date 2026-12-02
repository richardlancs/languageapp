import { Fragment, useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { api, call, toApiError } from '../api/client';
import type { Conversation, ConversationStatus, ConversationSummary, ConversationTurn, Recast } from '../api/types';
import { useRealtime } from '../attempts/realtime';
import { FocusHeader } from '../components/FocusHeader';
import { FocusNotFound, isMissing } from '../components/FocusNotFound';
import { quotaOf, type QuotaDetail } from '../billing/QuotaWall';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { formatNumber } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { RecordButton } from '../recorder/RecordButton';
import { Waveform } from '../recorder/Waveform';
import { LiveTranscript } from './FreeSpeechPage';
import { scenarioText } from './scenarioText';
import styles from './Speak.module.css';
import { StreamError } from './StreamError';
import { useStreamingTake } from './useStreamingTake';

/** One learner turn may run 60 s; most are 5-15 s. */
const TURN_MAX_MS = 60_000;

/** Partner text with recast words highlighted (marked and labelled, not colour-only). */
export function RecastText({ text, recasts, label }: { text: string; recasts: Recast[]; label: string }): ReactNode {
  if (!recasts.length) return text;
  const words = new Set(recasts.map((r) => r.word.toLowerCase()));
  const parts = text.split(/(\b[\p{L}']+\b)/u);
  return parts.map((p, i) =>
    words.has(p.toLowerCase()) ? (
      <span key={i} className={styles.recast} data-recast={p.toLowerCase()}>
        {p}
        <span className="visually-hidden"> ({label})</span>
      </span>
    ) : (
      <Fragment key={i}>{p}</Fragment>
    ),
  );
}

/** Merge a new or updated turn into the list (same index replaces). */
export function upsertTurn(turns: ConversationTurn[], turn: ConversationTurn): ConversationTurn[] {
  const i = turns.findIndex((x) => x.index === turn.index);
  if (i < 0) return [...turns, turn].sort((a, b) => a.index - b.index);
  const next = turns.slice();
  next[i] = { ...next[i], ...turn };
  return next;
}

export function SummaryView({ summary }: { summary: ConversationSummary }) {
  const { t } = useT();
  if (summary.learner_turns === 0)
    // Ended before the learner spoke: no stats, no praise.
    return (
      <div className="stack" data-testid="conversation-summary">
        <h2>{t('conv.summary.stoppedTitle')}</h2>
        <p>{t('conv.summary.stoppedLead')}</p>
      </div>
    );
  return (
    <div className="stack" data-testid="conversation-summary">
      <h2>{t('conv.summary.title')}</h2>
      <dl className={styles.stats}>
        <div>
          <dt>{t('conv.summary.turns')}</dt>
          <dd>{formatNumber(summary.learner_turns)}</dd>
        </div>
        <div>
          <dt>{t('conv.summary.speaking')}</dt>
          <dd>{t('speak.result.seconds', { s: summary.speaking_s })}</dd>
        </div>
        <div>
          <dt>{t('conv.summary.words')}</dt>
          <dd>{formatNumber(summary.words_spoken)}</dd>
        </div>
        <div>
          <dt>{t('conv.summary.intel')}</dt>
          <dd>{summary.average_intelligibility_0_100 === null ? t('conv.summary.intelNone') : formatNumber(summary.average_intelligibility_0_100)}</dd>
        </div>
      </dl>
      <p>{summary.text}</p>
      {summary.focus_words.length ? (
        <p>
          {t('conv.summary.focus')}{' '}
          {summary.focus_words.map((w, i) => (
            <Fragment key={w}>
              {i ? ', ' : ''}
              <strong lang="en">{w}</strong>
            </Fragment>
          ))}
        </p>
      ) : null}
    </div>
  );
}

/** The accessible name starts with the visible text (WCAG 2.5.3) and adds the turn number. */
export function PlayTurnButton({ n, playing, onPlay }: { n: number; playing: boolean; onPlay: () => void }) {
  const { t } = useT();
  return (
    // Its own row under the text, so the button never stretches the first line of the message.
    <div className={styles.turnActions}>
      <button type="button" className="btn small" onClick={onPlay} aria-label={t(playing ? 'conv.playingAria' : 'conv.playAria', { n })} aria-pressed={playing}>
        {playing ? t('conv.playing') : t('conv.play')}
      </button>
    </div>
  );
}

export function ConversationPage() {
  const { conversationId = '' } = useParams();
  const { t } = useT();
  const realtime = useRealtime();
  const nav = useNavigate();
  const [conv, setConv] = useState<Conversation | null>(null);
  const [status, setStatus] = useState<ConversationStatus>('active');
  const [error, setError] = useState<string | null>(null);
  const [quota, setQuota] = useState<QuotaDetail | null>(null);
  const [summary, setSummary] = useState<ConversationSummary | null>(null);
  const [playing, setPlaying] = useState<number | null>(null);
  const [ending, setEnding] = useState(false);
  const audio = useRef<HTMLAudioElement | null>(null);
  const played = useRef(new Set<number>());
  // The mic stays open between turns so each answer is recorded from the tap; released at the end.
  const take = useStreamingTake(realtime, TURN_MAX_MS, { keepMicOpen: true });
  const { phase, state, partial } = take;

  const play = useCallback((turn: ConversationTurn) => {
    if (!turn.audio_url) return;
    audio.current?.pause();
    const a = new Audio(turn.audio_url);
    audio.current = a;
    setPlaying(turn.index);
    a.onended = () => setPlaying((p) => (p === turn.index ? null : p));
    a.onerror = () => setPlaying((p) => (p === turn.index ? null : p));
    void a.play().catch(() => setPlaying(null));
  }, []);

  useEffect(() => {
    let off = false;
    call(api.GET('/v1/conversations/{conversation_id}', { params: { path: { conversation_id: conversationId } } }))
      .then((c) => {
        if (off) return;
        setConv(c);
        setStatus(c.status);
        for (const tr of c.turns) if (tr.role === 'partner' && tr.index > 0) played.current.add(tr.index);
      })
      .catch((e) => {
        if (off) return;
        const err = toApiError(e);
        setError(isMissing(err) ? 'not_found' : err.code);
      });
    return () => {
      off = true;
      audio.current?.pause();
    };
  }, [conversationId]);

  // Socket: turns (learner transcript, partner text, then partner audio) and status.
  useEffect(() => {
    let unsub: (() => void) | null = null;
    const id = window.setInterval(() => {
      const rt = realtime();
      if (!rt || unsub) return;
      unsub = rt.subscribe((m) => {
        if (m.type === 'conversation.turn' && m.payload.conversation_id === conversationId) {
          const turn = m.payload.turn;
          setConv((c) => (c ? { ...c, turns: upsertTurn(c.turns, turn) } : c));
          if (turn.role === 'partner' && turn.audio_url && !played.current.has(turn.index)) {
            played.current.add(turn.index);
            play(turn);
          }
        } else if (m.type === 'conversation.status' && m.payload.conversation_id === conversationId) {
          setStatus(m.payload.status);
        }
      });
    }, 50);
    return () => {
      window.clearInterval(id);
      unsub?.();
    };
  }, [realtime, conversationId, play]);

  // A finished learner take hands the turn to the partner.
  useEffect(() => {
    if (phase.kind === 'done' && status === 'active') {
      const id = window.setTimeout(() => take.cancel(), 0);
      return () => window.clearTimeout(id);
    }
  }, [phase.kind, status, take]);

  // The conversation is over: release the mic kept open between turns.
  const over = !!summary || status === 'ended' || status === 'abandoned';
  const { closeMic } = take;
  useEffect(() => {
    if (over) closeMic();
  }, [over, closeMic]);

  const end = useCallback(async () => {
    setEnding(true);
    take.cancel();
    take.closeMic();
    try {
      const s = await call(api.POST('/v1/conversations/{conversation_id}/end', { params: { path: { conversation_id: conversationId } } }));
      setSummary(s);
      setStatus('ended');
    } catch (e) {
      setError(toApiError(e).code);
      setQuota(quotaOf(e));
    } finally {
      setEnding(false);
    }
  }, [conversationId, take]);

  const learnerTurns = conv ? conv.turns.filter((x) => x.role === 'learner').length : 0;
  // Leave: ends a conversation in progress (summary on this page); after the summary it just goes back.
  const leave = () => {
    if (summary || status === 'ended') nav('/speak');
    else void end();
  };
  const header = (
    <FocusHeader
      onLeave={leave}
      busy={ending}
      confirm={!summary && status !== 'ended' && (learnerTurns > 0 || state.kind === 'recording') ? t('conv.leave.confirm') : null}
    />
  );
  if (error === 'not_found' && !conv) return <FocusNotFound title={t('conv.notFound.title')} linkLabel={t('conv.notFound.link')} to="/speak" />;
  if (error && !conv)
    return (
      <>
        {header}
        <ErrorNotice code={error} />
      </>
    );
  if (!conv)
    return (
      <>
        {header}
        <PageSkeleton label={t('shell.loading')} />
      </>
    );
  const sc = conv.scenario;
  const left = Math.max(0, sc.max_learner_turns - learnerTurns);
  const recording = state.kind === 'recording';
  const partnerTurn = status === 'partner_turn' || phase.kind === 'finishing';
  const canSpeak = status === 'active' && left > 0 && !summary;
  const begin = () =>
    void take.start({
      task: 'conversation_turn',
      itemId: null,
      conversationId,
      attemptId: async () =>
        (
          await call(
            api.POST('/v1/conversations/{conversation_id}/turns', {
              params: { path: { conversation_id: conversationId } },
              body: { audio: null },
              headers: { 'Idempotency-Key': crypto.randomUUID() },
            }),
          )
        ).attempt_id,
    });

  return (
    <section aria-labelledby="conv-h">
      {header}
      <h1 id="conv-h">{scenarioText(sc, 'title')}</h1>
      <ul className={styles.meta} aria-label={t('conv.meta.label')}>
        <li>
          {t('conv.meta.you')} {scenarioText(sc, 'learner_role')}
        </li>
        <li>
          {t('conv.meta.partner')} {scenarioText(sc, 'partner_role')}
        </li>
        <li>{t('conv.meta.levelTurns', { level: sc.level, turns: sc.max_learner_turns })}</li>
      </ul>
      <p>
        <strong>{t('conv.goal')}</strong> {scenarioText(sc, 'goal')}
      </p>

      <ol className={styles.chat} aria-label={t('conv.turns')} data-testid="turns">
        {conv.turns.map((turn) => (
          <li key={turn.index} className={`${styles.turn} ${turn.role === 'partner' ? styles.partner : styles.learner}`} data-role={turn.role}>
            <span className={styles.who}>{turn.role === 'partner' ? scenarioText(sc, 'partner_role') : t('conv.you')}</span>
            <span lang="en">
              {turn.role === 'partner' ? (
                <RecastText text={turn.text} recasts={turn.recasts} label={t('conv.recastLabel')} />
              ) : turn.text ? (
                turn.text
              ) : (
                <span className="muted">{t('conv.transcribing')}</span>
              )}
            </span>
            {turn.role === 'partner' && turn.recasts.length ? (
              <span className="muted" style={{ display: 'block', fontSize: 'var(--font-size-sm)' }}>
                {t('conv.recastHint', { words: turn.recasts.map((r) => r.word).join(', ') })}
              </span>
            ) : null}
            {turn.role === 'partner' && turn.audio_url ? (
              <PlayTurnButton n={turn.index + 1} playing={playing === turn.index} onPlay={() => play(turn)} />
            ) : null}
          </li>
        ))}
      </ol>

      {summary ? (
        <>
          <SummaryView summary={summary} />
          <div className="actions">
            <Link className="btn primary" to="/speak">
              {t('conv.again')}
            </Link>
            <Link className="btn" to="/today">
              {t('conv.home')}
            </Link>
          </div>
        </>
      ) : (
        <>
          <div aria-live="polite" className="muted" data-testid="conv-status">
            {partnerTurn ? (
              <span className={styles.speaking}>
                <span aria-hidden="true" />
                <span aria-hidden="true" />
                <span aria-hidden="true" />
                {t('conv.partnerThinking', { partner: scenarioText(sc, 'partner_role') })}
              </span>
            ) : canSpeak ? (
              t('conv.yourTurn', { left })
            ) : left === 0 ? (
              t('conv.noTurnsLeft')
            ) : null}
          </div>
          {canSpeak || recording ? (
            <div className={styles.center}>
              <RecordButton state={state} busy={(phase.kind === 'connecting' || phase.kind === 'finishing') && !recording} onStart={begin} onStop={take.stop} maxMs={TURN_MAX_MS} />
              <Waveform analyser={take.recorder.analyser} active={recording} />
            </div>
          ) : null}
          {recording ? <LiveTranscript words={partial} label={t('speak.live.title')} /> : null}
          {phase.kind === 'error' ? <StreamError code={phase.code} detail={phase.detail} quota={phase.quota} canRetry={take.canRetry} onRetry={begin} /> : null}
          {error ? <ErrorNotice code={error} quota={quota} /> : null}
          {left === 0 ? (
            <div className="actions">
              <button type="button" className="btn primary" onClick={() => void end()} disabled={ending || recording}>
                {ending ? t('conv.ending') : t('conv.end')}
              </button>
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}
