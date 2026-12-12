import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { useNavigate, useParams } from 'react-router';
import { toApiError } from '../api/client';
import type { Accent, Item } from '../api/types';
import { attemptStore } from '../attempts/store';
import { useRealtime } from '../attempts/realtime';
import type { AttemptOutcome } from '../attempts/watch';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { ClipPlayer } from '../results/playback';
import { drillFocusLabel, KIND_LABEL, phonesHint, stressShape } from './kinds';
import { TakeRecorder } from './TakeRecorder';
import { useT } from '../i18n/useT';
import { Icon } from '../components/Icon';
import { FocusHeader } from '../components/FocusHeader';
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

  // L plays the example (not while typing or with a dialog open).
  useEffect(() => {
    if (!ref) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key.toLowerCase() !== 'l' || e.metaKey || e.ctrlKey || e.altKey || e.repeat) return;
      const el = e.target as HTMLElement | null;
      if (el?.closest('input, textarea, select, [contenteditable]') || document.querySelector('dialog[open]')) return;
      // Never while a take is recording: the example would play into the microphone and be scored.
      if (document.querySelector('[data-state="recording"]')) return;
      e.preventDefault();
      void player.playUrl(ref.url, 1).catch(() => setMsg(t('practice.ref.unavailable')));
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [ref, player, t]);

  // No example recording: say so once, instead of showing two buttons that do nothing.
  if (!ref) return <p className="muted center" style={{ margin: 0 }}>{t('practice.ref.none')}</p>;

  return (
    <div className="stack" style={{ justifyItems: 'center' }}>
      <div className="row" style={{ justifyContent: 'center' }}>
        <button type="button" className="btn" onClick={() => play(1)} aria-keyshortcuts="L">
          <Icon name="play" /> {t('practice.ref.listen')}
          <kbd className="kbd-hint" aria-hidden="true">
            L
          </kbd>
        </button>
        <button type="button" className="btn" onClick={() => play(0.75)}>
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
      {msg ? (
        <p className="muted" role="status">
          {msg}
        </p>
      ) : null}
    </div>
  );
}

/**
 * The prompt: text, what to say for a pair, the example player and the phonetic hint (toggle).
 * Shared by drill, session and placement. `recorder` sits directly under the sentence (and the
 * pair instruction), above the secondary buttons, so Record is the first thing to press.
 */
export function Prompt({
  item,
  accent,
  onAccent,
  headingId,
  focusOnMount,
  recorder,
}: {
  item: Item;
  accent: Accent;
  onAccent: (a: Accent) => void;
  headingId: string;
  /** Move focus to the prompt (a new item in a session replaces the previous screen). */
  focusOnMount?: boolean;
  /** The record control, shown right under the sentence. */
  recorder?: ReactNode;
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
      <h1 id={headingId} ref={h1} tabIndex={focusOnMount ? -1 : undefined} lang="en" className="center prompt drill-prompt" style={{ overflowWrap: 'anywhere' }}>
        {item.text}
      </h1>
      {item.type === 'minimal_pair' ? (
        <p className="center muted pair-instruction" style={{ margin: '0 0 8px' }}>
          {t('practice.prompt.sayBoth')}
        </p>
      ) : null}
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
      {recorder}
      <div className="row" style={{ justifyContent: 'center', marginTop: 'var(--space-5)' }}>
        <ReferencePlayer item={item} accent={accent} onAccent={onAccent} />
        <button type="button" className="btn" aria-pressed={showSounds} onClick={() => setShowSounds((v) => !v)}>
          {t('practice.prompt.showSounds')}
        </button>
      </div>
      {showSounds ? (
        <p className="center" style={{ fontFamily: 'var(--font-phonetic)', color: 'var(--color-text-muted)', margin: '8px 0 0' }} aria-label={t('practice.prompt.soundsLabel', { sounds: phonesHint(item, accent) })}>
          {phonesHint(item, accent)}
        </p>
      ) : null}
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

  const focus = drillFocusLabel(item);
  return (
    <section aria-labelledby="drill-prompt">
      <FocusHeader onLeave={() => nav('/practice')}>
        <span className="caption">
          {KIND_LABEL[item.type]}
          {focus ? ` · ${t('practice.focus', { skill: focus })}` : ''}
        </span>
      </FocusHeader>
      <Prompt
        item={item}
        accent={accent}
        onAccent={setAccent}
        headingId="drill-prompt"
        recorder={<TakeRecorder key={item.id} item={item} realtime={realtime} onScored={onScored} />}
      />
    </section>
  );
}
