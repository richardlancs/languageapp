import { idb } from './idb';

/**
 * Forget everything offline mode stored on this device: the downloaded drill pack, recordings
 * and takes waiting to upload. Called on logout, so a shared phone or laptop keeps no voice
 * recordings of the previous learner (takes not yet uploaded are lost, by design).
 */
export async function clearOfflineData(): Promise<void> {
  if (typeof indexedDB === 'undefined') return;
  await Promise.all((['pack', 'audio', 'queue'] as const).map((s) => idb.clear(s).catch(() => undefined)));
}
