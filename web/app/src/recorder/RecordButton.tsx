import type { CSSProperties } from 'react';
import { config } from '../config';
import { useT } from '../i18n/useT';
import { noSpeechYet, type RecorderState } from './recorder';
import styles from './RecordButton.module.css';
import { Icon } from '../components/Icon';

export function formatClock(ms: number): string {
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/** 88 px record button. Space or Enter toggles it; aria-pressed while recording. */
export function RecordButton({
  state,
  busy,
  onStart,
  onStop,
  maxMs = config.maxRecordingMs,
}: {
  state: RecorderState;
  /** Uploading or scoring: the button is disabled and morphs into a rounded square. */
  busy: boolean;
  onStart: () => void;
  onStop: () => void;
  maxMs?: number;
}) {
  const { t } = useT();
  const recording = state.kind === 'recording';
  const requesting = state.kind === 'requesting';
  const stopping = state.kind === 'stopping';
  const disabled = busy || requesting || stopping;
  const level = recording ? state.level : 0;
  const label = recording ? t('recorder.stop') : requesting ? t('recorder.allowMic') : busy || stopping ? t('recorder.checking') : t('recorder.record');
  return (
    <div className={styles.wrap}>
      <button
        type="button"
        className={styles.record}
        data-state={recording ? 'recording' : busy ? 'busy' : state.kind}
        aria-pressed={recording}
        aria-label={recording ? t('recorder.stopAria') : t('recorder.record')}
        disabled={disabled}
        onClick={recording ? onStop : onStart}
        style={{ '--level': level } as CSSProperties}
      >
        {busy || stopping ? <Icon name="ellipsis" /> : <Icon name={recording ? 'stop' : 'record'} />}
        <span>{label}</span>
      </button>
      <p className={styles.timer} aria-hidden={!recording}>
        {recording ? (
          <>
            <span className={styles.dot} aria-hidden="true" /> {t('recorder.timer', { elapsed: formatClock(state.elapsedMs), max: formatClock(maxMs) })}
          </>
        ) : (
          ' '
        )}
      </p>
      {noSpeechYet(state) ? (
        <p className="muted" role="status" data-testid="no-speech-hint">
          {t('recorder.noSpeechHint')}
        </p>
      ) : null}
    </div>
  );
}
