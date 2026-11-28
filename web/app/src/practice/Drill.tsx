import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { api, call, toApiError } from '../api/client';
import type { Accent, Item } from '../api/types';
import { attemptStore } from '../attempts/store';
import { useRealtime } from '../attempts/realtime';
import type { AttemptOutcome } from '../attempts/watch';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, Spinner } from '../components/ui';
import { ClipPlayer } from '../results/playback';
import { KIND_LABEL, phonesHint, skillLabel } from './kinds';
import { TakeRecorder } from './TakeRecorder';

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

/** The prompt: text, phonetic hint (toggle) and the example player. Shared by drill, session and placement. */
export function Prompt({
  item,
  accent,
  onAccent,
  headingId,
  focusOnMount,
}: {
  item: Item;
  accent: Accent;
  onAccent: (a: Accent) => void;
  headingId: string;
  /** Move focus to the prompt (a new item in a session replaces the previous screen). */
  focusOnMount?: boolean;
}) {
  const [showSounds, setShowSounds] = useState(true);
  const h1 = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (focusOnMount) h1.current?.focus();
  }, [focusOnMount, item.id]);
  return (
    <>
      <h1 id={headingId} ref={h1} tabIndex={focusOnMount ? -1 : undefined} lang="en" className="center prompt" style={{ fontSize: 'var(--font-size-prompt)', margin: '32px 0 8px', overflowWrap: 'anywhere' }}>
        {item.text}
      </h1>
      {showSounds ? (
        <p className="center" style={{ fontFamily: 'var(--font-phonetic)', color: 'var(--color-text-muted)', margin: 0 }} aria-label={`Sounds: ${phonesHint(item, accent)}`}>
          {phonesHint(item, accent)}
        </p>
      ) : null}
      <div className="row" style={{ justifyContent: 'center', marginTop: 16 }}>
        <ReferencePlayer item={item} accent={accent} onAccent={onAccent} />
        <button type="button" className="btn" aria-pressed={showSounds} onClick={() => setShowSounds((v) => !v)}>
          Show sounds
        </button>
      </div>
    </>
  );
}

export function Drill() {
  const { itemId = '' } = useParams();
  const nav = useNavigate();
  const { me } = useAuth();
  const [loaded, setLoaded] = useState<{ id: string; item: Item | null; error: string | null } | null>(null);
  const item = loaded?.id === itemId ? loaded.item : null;
  const loadError = loaded?.id === itemId ? loaded.error : null;
  const [accent, setAccent] = useState<Accent>(me?.target_accent ?? 'us');
  const realtime = useRealtime();

  useEffect(() => {
    let cancelled = false;
    call(api.GET('/v1/items/{item_id}', { params: { path: { item_id: itemId } } }))
      .then((it) => !cancelled && setLoaded({ id: itemId, item: it, error: null }))
      .catch((e) => !cancelled && setLoaded({ id: itemId, item: null, error: toApiError(e).code }));
    return () => {
      cancelled = true;
    };
  }, [itemId]);

  const onScored = useCallback(
    (attemptId: string, outcome: AttemptOutcome, recording: Blob) => {
      attemptStore.put(attemptId, { itemId, outcome, recording });
      nav(`/practice/${itemId}/result/${attemptId}`);
    },
    [itemId, nav],
  );

  if (loadError) return <ErrorNotice code={loadError} headingLevel={2} />;
  if (!item) return <Spinner label="Loading…" />;

  const focus = skillLabel(item.primary_skill);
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
      <Prompt item={item} accent={accent} onAccent={setAccent} headingId="drill-prompt" />
      <TakeRecorder key={item.id} item={item} realtime={realtime} onScored={onScored} />
    </section>
  );
}
