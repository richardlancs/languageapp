import type { CSSProperties } from 'react';
import { config } from '../config';
import type { RecorderState } from './recorder';
import styles from './RecordButton.module.css';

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
}: {
  state: RecorderState;
  /** Uploading or scoring: the button is disabled and shows a spinner. */
  busy: boolean;
  onStart: () => void;
  onStop: () => void;
}) {
  const recording = state.kind === 'recording';
  const requesting = state.kind === 'requesting';
  const stopping = state.kind === 'stopping';
  const disabled = busy || requesting || stopping;
  const level = recording ? state.level : 0;
  const label = recording ? 'Stop' : requesting ? 'Allow mic…' : busy || stopping ? 'Checking…' : 'Record';
  return (
    <div className={styles.wrap}>
      <button
        type="button"
        className={styles.record}
        data-state={recording ? 'recording' : busy ? 'busy' : state.kind}
        aria-pressed={recording}
        aria-label={recording ? 'Stop recording' : 'Record'}
        disabled={disabled}
        onClick={recording ? onStop : onStart}
        style={{ '--level': level } as CSSProperties}
      >
        {busy || stopping ? <span className="spinner" aria-hidden="true" /> : <span aria-hidden="true">{recording ? '■' : '●'}</span>}
        <span>{label}</span>
      </button>
      <p className={styles.timer} aria-hidden={!recording}>
        {recording ? (
          <>
            <span className={styles.dot} aria-hidden="true" /> Recording {formatClock(state.elapsedMs)} / {formatClock(config.maxRecordingMs)}
          </>
        ) : (
          ' '
        )}
      </p>
    </div>
  );
}
