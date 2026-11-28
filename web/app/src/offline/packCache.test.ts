import 'fake-indexeddb/auto';
import { createHash } from 'node:crypto';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { idb, resetIdbForTests } from './idb';
import { getPack, getReferenceAudio, refreshPack } from './packCache';

const bytes = new Uint8Array([9, 8, 7, 6]);
const sha = createHash('sha256').update(bytes).digest('hex');

function manifest(version: number, hash = sha) {
  return {
    pack_id: 'p1',
    version,
    created_at: '2026-11-01T00:00:00Z',
    expires_at: '2026-11-08T00:00:00Z',
    items: [{ id: 'it1', text: 'think', reference_audio: [] }],
    audio: [{ item_id: 'it1', accent: 'us', url: '/a/it1.wav', sha256: hash, bytes: 4 }],
  };
}
function fakeFetch(m: ReturnType<typeof manifest>) {
  return vi.fn(async (url: string) =>
    url.startsWith('/v1/drill-packs')
      ? new Response(JSON.stringify(m), { status: 200 })
      : new Response(bytes, { status: 200, headers: { 'content-type': 'audio/wav' } }),
  ) as unknown as typeof fetch & ReturnType<typeof vi.fn>;
}

beforeEach(async () => {
  resetIdbForTests();
  await idb.clear('pack');
  await idb.clear('audio');
});

describe('drill pack cache', () => {
  it('stores the manifest and audio, and reads the audio back', async () => {
    const f = fakeFetch(manifest(1));
    const r = await refreshPack({ l1: 'ja', accent: 'us' }, f);
    expect(r.updated).toBe(true);
    expect((await getPack())?.version).toBe(1);
    const blob = await getReferenceAudio('it1', 'us');
    expect(blob?.size).toBe(4);
    expect(blob?.type).toBe('audio/wav');
    expect(String((f as unknown as ReturnType<typeof vi.fn>).mock.calls[0][0])).toBe('/v1/drill-packs?l1=ja&accent=us&size=20');
  });

  it('skips the audio download when the version is unchanged, refreshes when it changes', async () => {
    await refreshPack({ l1: 'ja', accent: 'us' }, fakeFetch(manifest(1)));
    const same = fakeFetch(manifest(1));
    expect((await refreshPack({ l1: 'ja', accent: 'us' }, same)).updated).toBe(false);
    expect(same).toHaveBeenCalledTimes(1);
    const next = fakeFetch(manifest(2));
    expect((await refreshPack({ l1: 'ja', accent: 'us' }, next)).updated).toBe(true);
    expect((await getPack())?.version).toBe(2);
  });

  it('keeps the previous pack when a file fails its checksum', async () => {
    await refreshPack({ l1: 'ja', accent: 'us' }, fakeFetch(manifest(1)));
    await expect(refreshPack({ l1: 'ja', accent: 'us' }, fakeFetch(manifest(2, 'deadbeef')))).rejects.toThrow(/checksum/);
    expect((await getPack())?.version).toBe(1);
  });
});
