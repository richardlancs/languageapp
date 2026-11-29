import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { toApiError } from '../api/client';
import type { Accent, Item } from '../api/types';
import { attemptStore } from '../attempts/store';
import { useRealtime } from '../attempts/realtime';
import type { AttemptOutcome } from '../attempts/watch';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { ClipPlayer } from '../results/playback';
import { KIND_LABEL, phonesHint, skillLabel, stressShape } from './kinds';
import { TakeRecorder } from './TakeRecorder';
import { useT } from '../i18n/useT';
import { Icon } from '../components/Icon';
import { cachedItem, loadItem } from './prefetch';

export function ReferencePlayer({ item, accent, onAccent }: { item: Item; accent: Accent; onAccent: (a: Accent) => void }) {
  const { t } = useT();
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
      setMsg(t('practice.ref.unavailable'));
    }
  };

  return (
    <div className="stack" style={{ justifyItems: 'center' }}>
      <div className="row" style={{ justifyContent: 'center' }}>
        <button type="button" className="btn" onClick={() => play(1)} disabled={!ref}>
          <Icon name="play" /> {t('practice.ref.listen')}
        </button>
        <button type="button" className="btn" onClick={() => play(0.75)} disabled={!ref}>
          <Icon name="slow" /> {t('practice.ref.slow')}
        </button>
        {accents.length > 1 ? (
          <div className="row" role="group" aria-label={t('practice.ref.accent')} style={{ gap: 4 }}>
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
      {!ref ? <p className="muted">{t('practice.ref.none')}</p> : null}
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
  const { t } = useT();
  // The ARPAbet spelling is detail for those who want it; the default is the word and its stress.
  const [showSounds, setShowSounds] = useState(false);
  const shape = stressShape(item, accent);
  const h1 = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (focusOnMount) h1.current?.focus();
  }, [focusOnMount, item.id]);
  return (
    <>
      <h1 id={headingId} ref={h1} tabIndex={focusOnMount ? -1 : undefined} lang="en" className="center prompt" style={{ fontSize: 'var(--font-size-prompt)', margin: '32px 0 8px', overflowWrap: 'anywhere' }}>
        {item.text}
      </h1>
      {shape ? (
        <p className="stress-shape" aria-label={t('practice.prompt.stressShape', { n: shape.stressed + 1, total: shape.syllables })}>
          {Array.from({ length: shape.syllables }, (_, i) => (
            <span key={i} data-stressed={i === shape.stressed || undefined} aria-hidden="true" />
          ))}
          <span className="stress-shape-text" aria-hidden="true">
            {t('practice.prompt.stressShape', { n: shape.stressed + 1, total: shape.syllables })}
          </span>
        </p>
      ) : null}
      {showSounds ? (
        <p className="center" style={{ fontFamily: 'var(--font-phonetic)', color: 'var(--color-text-muted)', margin: 0 }} aria-label={t('practice.prompt.soundsLabel', { sounds: phonesHint(item, accent) })}>
          {phonesHint(item, accent)}
        </p>
      ) : null}
      <div className="row" style={{ justifyContent: 'center', marginTop: 16 }}>
        <ReferencePlayer item={item} accent={accent} onAccent={onAccent} />
        <button type="button" className="btn" aria-pressed={showSounds} onClick={() => setShowSounds((v) => !v)}>
          {t('practice.prompt.showSounds')}
        </button>
      </div>
    </>
  );
}

export function Drill() {
  const { t } = useT();
  const { itemId = '' } = useParams();
  const nav = useNavigate();
  const { me } = useAuth();
  // A preloaded item renders on the first frame, with no loading state.
  const [loaded, setLoaded] = useState<{ id: string; item: Item | null; error: string | null } | null>(() => {
    const it = cachedItem(itemId);
    return it ? { id: itemId, item: it, error: null } : null;
  });
  const item = loaded?.id === itemId ? loaded.item : null;
  const loadError = loaded?.id === itemId ? loaded.error : null;
  const [accent, setAccent] = useState<Accent>(me?.target_accent ?? 'us');
  const realtime = useRealtime();

  useEffect(() => {
    let cancelled = false;
    loadItem(itemId)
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
  if (!item) return <PageSkeleton label={t('shell.loading')} />;

  const focus = skillLabel(item.primary_skill);
  return (
    <section aria-labelledby="drill-prompt">
      <div className="row spread">
        <Link className="btn small" to="/practice" aria-label={t('practice.drill.close')}>
          <Icon name="close" />
        </Link>
        <span className="muted">
          {KIND_LABEL[item.type]}
          {focus ? ` · ${t('practice.focus', { skill: focus })}` : ''}
        </span>
      </div>
      <Prompt item={item} accent={accent} onAccent={setAccent} headingId="drill-prompt" />
      <TakeRecorder key={item.id} item={item} realtime={realtime} onScored={onScored} />
    </section>
  );
}
