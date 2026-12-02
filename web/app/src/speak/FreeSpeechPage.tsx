import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router';
import { api, call, toApiError } from '../api/client';
import type { Item } from '../api/types';
import { useRealtime } from '../attempts/realtime';
import { ErrorNotice, PageSkeleton, StatusLine } from '../components/ui';
import { useT } from '../i18n/useT';
import { formatClock, RecordButton } from '../recorder/RecordButton';
import { Waveform } from '../recorder/Waveform';
import { FREE_SPEECH_MAX_MS, promptInfo } from './freeSpeech';
import { FreeSpeechResultView, Transcript } from './FreeSpeechView';
import styles from './Speak.module.css';
import { StreamError } from './StreamError';
import { useStreamingTake } from './useStreamingTake';

/** Live partial transcript (polite live region; words only grow). */
export function LiveTranscript({ words, label }: { words: Parameters<typeof Transcript>[0]['result'] | null; label: string }) {
  const { t } = useT();
  return (
    <div className="card" aria-live="polite" aria-atomic="false">
      <h2 className="muted" style={{ margin: 0, fontSize: 'var(--font-size-sm)' }}>
        {label}
      </h2>
      <div className={styles.live} data-testid="live-transcript">
        {words && words.words.length ? <Transcript result={words} label={label} /> : <span className="muted">{t('speak.live.waiting')}</span>}
      </div>
    </div>
  );
}

export function FreeSpeechPage() {
  const { itemId = '' } = useParams();
  const { t } = useT();
  const realtime = useRealtime();
  const [item, setItem] = useState<Item | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const take = useStreamingTake(realtime);
  const { phase, state, partial } = take;

  useEffect(() => {
    let off = false;
    call(api.GET('/v1/items/{item_id}', { params: { path: { item_id: itemId } } }))
      .then((it) => !off && setItem(it))
      .catch((e) => !off && setLoadError(toApiError(e).code));
    return () => {
      off = true;
    };
  }, [itemId]);

  if (loadError) return <ErrorNotice code={loadError} />;
  if (!item) return <PageSkeleton label={t('shell.loading')} />;
  const info = promptInfo(item);
  const recording = state.kind === 'recording';
  const busy = phase.kind === 'connecting' || phase.kind === 'finishing';
  const begin = () => void take.start({ task: info.task, itemId: item.id, conversationId: null });

  return (
    <section aria-labelledby="fs-h">
      <p className="muted" style={{ margin: 0 }}>
        {t(`speak.task.${info.task}`)}
      </p>
      <h1 id="fs-h" lang="en">
        {item.text}
      </h1>
      {info.imageUrl ? <img className={styles.picture} src={info.imageUrl} alt={info.imageAlt ?? t('speak.pictureAlt')} /> : null}

      {phase.kind === 'done' ? (
        <>
          <h2>{t('speak.result.title')}</h2>
          <FreeSpeechResultView result={phase.result} feedback={phase.feedback} />
          <div className="actions">
            <button type="button" className="btn primary" onClick={() => take.cancel()}>
              {t('speak.tryAgain')}
            </button>
            <Link className="btn" to="/speak">
              {t('speak.otherPrompt')}
            </Link>
          </div>
        </>
      ) : (
        <>
          <p className="lead">{t('speak.instructions', { max: Math.round(FREE_SPEECH_MAX_MS / 1000) })}</p>
          <div className={styles.center}>
            <RecordButton state={state} busy={busy && !recording} onStart={begin} onStop={take.stop} maxMs={FREE_SPEECH_MAX_MS} />
            <Waveform analyser={take.recorder.analyser} active={recording} />
            {recording ? <p className="muted">{t('speak.left', { time: formatClock(Math.max(0, FREE_SPEECH_MAX_MS - state.elapsedMs)) })}</p> : null}
          </div>
          {recording || phase.kind === 'finishing' ? <LiveTranscript words={partial} label={t('speak.live.title')} /> : null}
          {phase.kind === 'finishing' ? <StatusLine label={t('speak.finishing')} /> : null}
          {phase.kind === 'error' ? <StreamError code={phase.code} detail={phase.detail} canRetry={take.canRetry} onRetry={begin} /> : null}
        </>
      )}
    </section>
  );
}
