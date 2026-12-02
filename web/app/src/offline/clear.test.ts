import 'fake-indexeddb/auto';
import { beforeEach, describe, expect, it } from 'vitest';
import { clearOfflineData } from './clear';
import { idb, resetIdbForTests } from './idb';

describe('clearOfflineData', () => {
  beforeEach(async () => {
    resetIdbForTests();
    await Promise.all((['pack', 'audio', 'queue'] as const).map((s) => idb.clear(s)));
  });

  it('removes the pack, recordings and queued takes', async () => {
    await idb.put('pack', { items: [] }, 'current');
    await idb.put('audio', new Uint8Array([1, 2, 3]), 'take-1');
    await idb.put('queue', { client_attempt_id: 'take-1', state: 'queued' });

    await clearOfflineData();

    expect(await idb.keys('pack')).toEqual([]);
    expect(await idb.keys('audio')).toEqual([]);
    expect(await idb.all('queue')).toEqual([]);
  });

  it('is a no-op on an empty database', async () => {
    await expect(clearOfflineData()).resolves.toBeUndefined();
  });
});
