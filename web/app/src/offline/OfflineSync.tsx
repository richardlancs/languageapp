import { useEffect } from 'react';
import { useAuth } from '../auth/AuthContext';
import { refreshPack } from './packCache';
import { flushQueue, pollResults } from './queue';
import { useOnline } from './useOnline';

/** Renders nothing: keeps the drill pack fresh when signed in, and flushes the queue on reconnect. */
export function OfflineSync() {
  const { me } = useAuth();
  const online = useOnline();
  const l1 = me?.l1;
  const accent = me?.target_accent ?? 'us';
  useEffect(() => {
    if (!online) return;
    void flushQueue().then(() => pollResults()).catch(() => undefined);
  }, [online]);
  useEffect(() => {
    if (!online || !l1) return;
    void refreshPack({ l1, accent }).catch(() => undefined);
  }, [online, l1, accent]);
  return null;
}
