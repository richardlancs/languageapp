import type { FeedbackTip, ScoringResult } from '../api/types';
import { readCookie } from '../api/client';
import { idb } from './idb';
import type { BatchAttemptAck, QueuedAttempt } from './types';

/** Interface 2 allows at most 20 attempts per batch request. */
export const BATCH_SIZE = 20;

const EXT: Record<string, string> = { 'audio/webm': 'webm', 'audio/ogg': 'ogg', 'audio/wav': 'wav', 'audio/mp4': 'm4a' };
const extFor = (mime: string) => EXT[mime.split(';')[0]] ?? 'webm';

const listeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());
export const queueEvents = {
  subscribe(l: () => void) {
    listeners.add(l);
    return () => void listeners.delete(l);
  },
};

export async function listQueue(): Promise<QueuedAttempt[]> {
  const all = await idb.all<QueuedAttempt>('queue');
  return all.sort((a, b) => a.recorded_at.localeCompare(b.recorded_at));
}

/** Save a take on this device with its own UUID; the server dedupes on it. */
export async function enqueueAttempt(input: { itemId: string; itemText: string; audio: Blob; localResult?: unknown }): Promise<QueuedAttempt> {
  const rec: QueuedAttempt = {
    client_attempt_id: crypto.randomUUID(),
    item_id: input.itemId,
    item_text: input.itemText,
    recorded_at: new Date().toISOString(),
    mime_type: input.audio.type || 'audio/webm',
    audio: await input.audio.arrayBuffer(),
    ...(input.localResult !== undefined ? { local_result: input.localResult } : {}),
    status: 'queued',
    attempt_id: null,
    result: null,
    feedback: [],
    error: null,
  };
  await idb.put('queue', rec);
  notify();
  return rec;
}

export async function removeAttempt(id: string) {
  await idb.del('queue', id);
  notify();
}

async function patch(id: string, fields: Partial<QueuedAttempt>) {
  const cur = await idb.get<QueuedAttempt>('queue', id);
  if (cur) await idb.put('queue', { ...cur, ...fields });
}

function csrfHeaders(): Record<string, string> {
  const token = readCookie('cs_csrf');
  return token ? { 'X-CSRF-Token': token } : {};
}

let flushing: Promise<number> | null = null;

/**
 * Upload every queued attempt in batches of 20 (POST /v1/attempts/batch). Safe to call often and
 * to retry: the server is idempotent on client_attempt_id. Returns how many were accepted.
 */
export function flushQueue(fetchImpl: typeof fetch = fetch): Promise<number> {
  flushing ??= doFlush(fetchImpl).finally(() => {
    flushing = null;
  });
  return flushing;
}

async function doFlush(fetchImpl: typeof fetch): Promise<number> {
  const pending = (await listQueue()).filter((a) => (a.status === 'queued' || a.status === 'uploading') && a.audio);
  let accepted = 0;
  for (let i = 0; i < pending.length; i += BATCH_SIZE) {
    const chunk = pending.slice(i, i + BATCH_SIZE);
    for (const a of chunk) await patch(a.client_attempt_id, { status: 'uploading' });
    notify();
    const fd = new FormData();
    const meta = chunk.map((a) => ({
      client_attempt_id: a.client_attempt_id,
      item_id: a.item_id,
      recorded_at: a.recorded_at,
      ...(a.local_result !== undefined ? { local_result: a.local_result } : {}),
    }));
    fd.append('attempts', new Blob([JSON.stringify(meta)], { type: 'application/json' }), 'attempts.json');
    for (const a of chunk) fd.append(`audio_${a.client_attempt_id}`, new Blob([a.audio as ArrayBuffer], { type: a.mime_type }), `${a.client_attempt_id}.${extFor(a.mime_type)}`);

    const back = async (fields: Partial<QueuedAttempt> = {}) => {
      for (const a of chunk) await patch(a.client_attempt_id, { status: 'queued', ...fields });
      notify();
    };
    let res: Response;
    try {
      res = await fetchImpl('/v1/attempts/batch', { method: 'POST', body: fd, credentials: 'include', headers: csrfHeaders() });
    } catch {
      await back();
      break; // offline: keep everything queued for the next reconnect
    }
    if (res.status === 401 || res.status === 403 || res.status === 429 || res.status >= 500) {
      await back();
      break;
    }
    if (!res.ok) {
      for (const a of chunk) await patch(a.client_attempt_id, { status: 'failed', error: `http_${res.status}`, audio: null });
      notify();
      continue;
    }
    const body = (await res.json()) as BatchAttemptAck[] | { attempts: BatchAttemptAck[] };
    const acks = Array.isArray(body) ? body : body.attempts;
    const byId = new Map(acks.map((x) => [x.client_attempt_id, x]));
    for (const a of chunk) {
      const ack = byId.get(a.client_attempt_id);
      if (!ack) {
        await patch(a.client_attempt_id, { status: 'queued' });
      } else if (ack.status === 'failed') {
        await patch(a.client_attempt_id, { status: 'failed', attempt_id: ack.attempt_id, audio: null, error: 'rejected' });
      } else {
        accepted++;
        await patch(a.client_attempt_id, { status: 'uploaded', attempt_id: ack.attempt_id, audio: null, error: null });
      }
    }
    notify();
  }
  return accepted;
}

interface AttemptView {
  status: string;
  result: ScoringResult | null;
  feedback?: FeedbackTip[];
  failure?: { code: string } | null;
}

/** Fetch server results for uploaded attempts. Returns how many are still waiting. */
export async function pollResults(fetchImpl: typeof fetch = fetch): Promise<number> {
  const waiting = (await listQueue()).filter((a) => a.status === 'uploaded' && a.attempt_id);
  let still = 0;
  for (const a of waiting) {
    try {
      const res = await fetchImpl(`/v1/attempts/${a.attempt_id}`, { credentials: 'include' });
      if (!res.ok) {
        still++;
        continue;
      }
      const v = (await res.json()) as AttemptView;
      if (v.status === 'scored' && v.result) await patch(a.client_attempt_id, { status: 'scored', result: v.result, feedback: v.feedback ?? [] });
      else if (v.status === 'failed') await patch(a.client_attempt_id, { status: 'failed', error: v.failure?.code ?? 'scoring_failed' });
      else still++;
    } catch {
      still++;
    }
  }
  notify();
  return still;
}
