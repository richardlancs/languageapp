import 'fake-indexeddb/auto';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { RESULT } from '../test/fixtures';
import { idb, resetIdbForTests } from './idb';
import { BATCH_SIZE, enqueueAttempt, flushQueue, listQueue, pollResults } from './queue';

const take = () => new Blob([new Uint8Array([1, 2, 3, 4])], { type: 'audio/webm' });
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

beforeEach(async () => {
  resetIdbForTests();
  await idb.clear('queue');
});

describe('offline attempt queue', () => {
  it('saves takes with a client UUID and the audio, with no invented result', async () => {
    const a = await enqueueAttempt({ itemId: 'item-1', itemText: 'think', audio: take() });
    expect(a.client_attempt_id).toMatch(/^[0-9a-f-]{36}$/);
    const [stored] = await listQueue();
    expect(stored).toMatchObject({ status: 'queued', result: null, attempt_id: null });
    expect(stored.audio?.byteLength).toBe(4);
    expect('local_result' in stored).toBe(false);
  });

  it('flushes in batches of at most 20 with one audio part per attempt, then keeps server ids', async () => {
    for (let i = 0; i < BATCH_SIZE + 3; i++) await enqueueAttempt({ itemId: `i${i}`, itemText: 'w', audio: take() });
    const bodies: FormData[] = [];
    const fetchMock = vi.fn(async (_url: string, init?: RequestInit) => {
      const fd = init?.body as FormData;
      bodies.push(fd);
      const meta = JSON.parse(await (fd.get('attempts') as Blob).text()) as { client_attempt_id: string }[];
      return json(meta.map((m, i) => ({ client_attempt_id: m.client_attempt_id, attempt_id: `srv-${bodies.length}-${i}`, status: 'uploaded' })));
    });
    expect(await flushQueue(fetchMock as unknown as typeof fetch)).toBe(BATCH_SIZE + 3);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(fetchMock.mock.calls[0][0]).toBe('/v1/attempts/batch');
    expect([...bodies[0].keys()].filter((k) => k.startsWith('audio_'))).toHaveLength(BATCH_SIZE);
    const q = await listQueue();
    expect(q.every((a) => a.status === 'uploaded' && a.attempt_id && a.audio === null)).toBe(true);
  });

  it('stays queued when offline and succeeds on the retry (same client ids)', async () => {
    const a = await enqueueAttempt({ itemId: 'i', itemText: 'w', audio: take() });
    const down = vi.fn(async () => {
      throw new TypeError('offline');
    });
    expect(await flushQueue(down as unknown as typeof fetch)).toBe(0);
    expect((await listQueue())[0]).toMatchObject({ status: 'queued', client_attempt_id: a.client_attempt_id });
    const up = vi.fn(async () => json([{ client_attempt_id: a.client_attempt_id, attempt_id: 'srv-1', status: 'uploaded' }]));
    expect(await flushQueue(up as unknown as typeof fetch)).toBe(1);
  });

  it('keeps attempts on 401 and 5xx, marks them failed on 4xx', async () => {
    await enqueueAttempt({ itemId: 'i', itemText: 'w', audio: take() });
    await flushQueue((async () => json({}, 401)) as unknown as typeof fetch);
    expect((await listQueue())[0].status).toBe('queued');
    await flushQueue((async () => json({}, 503)) as unknown as typeof fetch);
    expect((await listQueue())[0].status).toBe('queued');
    await flushQueue((async () => json({}, 422)) as unknown as typeof fetch);
    expect((await listQueue())[0]).toMatchObject({ status: 'failed', error: 'http_422' });
  });

  it('stores the server result when it arrives and waits otherwise', async () => {
    const a = await enqueueAttempt({ itemId: 'i', itemText: 'w', audio: take() });
    await flushQueue((async () => json([{ client_attempt_id: a.client_attempt_id, attempt_id: 'srv-1', status: 'uploaded' }])) as unknown as typeof fetch);
    expect(await pollResults((async () => json({ status: 'scoring', result: null })) as unknown as typeof fetch)).toBe(1);
    expect((await listQueue())[0].status).toBe('uploaded');
    expect(await pollResults((async () => json({ status: 'scored', result: RESULT, feedback: [] })) as unknown as typeof fetch)).toBe(0);
    expect((await listQueue())[0]).toMatchObject({ status: 'scored', result: { overall_0_100: RESULT.overall_0_100 } });
  });
});
