import { useEffect, useState, useSyncExternalStore } from 'react';
import { browserRecorderDeps, Recorder, type RecorderDeps } from './recorder';

export function useRecorder(deps?: RecorderDeps) {
  const [recorder] = useState(() => new Recorder(deps ?? browserRecorderDeps()));
  useEffect(() => () => recorder.dispose(), [recorder]);
  const state = useSyncExternalStore(
    (fn) => recorder.subscribe(fn),
    () => recorder.getState(),
  );
  return { recorder, state };
}
