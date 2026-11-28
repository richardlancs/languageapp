import { useCallback, useEffect, useState } from 'react';
import { flushQueue, listQueue, pollResults, queueEvents } from './queue';
import type { QueuedAttempt } from './types';
import { useOnline } from './useOnline';

/** Queue contents, kept live; flushes on reconnect and polls for server results while online. */
export function useQueue() {
  const online = useOnline();
  const [items, setItems] = useState<QueuedAttempt[]>([]);
  const reload = useCallback(() => void listQueue().then(setItems).catch(() => undefined), []);

  useEffect(() => {
    reload();
    return queueEvents.subscribe(reload);
  }, [reload]);

  const waiting = items.some((a) => a.status === 'queued' || a.status === 'uploading' || a.status === 'uploaded');
  useEffect(() => {
    if (!online || !waiting) return;
    let stop = false;
    const tick = async () => {
      await flushQueue().catch(() => undefined);
      await pollResults().catch(() => undefined);
    };
    void tick();
    const id = setInterval(() => !stop && void tick(), 1500);
    return () => {
      stop = true;
      clearInterval(id);
    };
  }, [online, waiting]);

  return { items, online };
}
