/**
 * Stand-in for the Phase 4 backend (interfaces 1-3 of docs/phase4-plan.md), used when MOCK=1:
 * GET /v1/drill-packs (items + reference audio from the Phase 2 bank, sha256 per file, immutable per
 * version), POST /v1/attempts/batch (idempotent on client_attempt_id, scores 1.5 s after upload),
 * GET /v1/attempts/{id} for those attempts, POST/DELETE /v1/devices (Web Push subscriptions), GET /v1/config (push.web_push_public_key) and
 * GET/PUT /v1/me/reminders ({enabled, local_time}). GET /__mock/reminders shows the stored preference.
 * Test hooks: POST /__mock/pack-version bumps the pack version; GET /__mock/devices and
 * GET /__mock/batches show what the server received. State resets on register/login.
 */
import { createHash, randomUUID } from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { components } from '../src/api/schema';
import { BANK, synthResult } from './phase2-mock.ts';
import { toneWav } from './phase3-mock.ts';

type S = components['schemas'];
const PACK_ITEMS = BANK.slice(0, 3);
// The public sample key from the Web Push docs; the mock never sends a push.
const VAPID_PUBLIC_KEY = 'BEl62iUYgUivxIkv69yViEuiBIa-Ib9-SkvMeAtA3LFgDzkrxZJjSgSnfckjBJuBkr3qBUYIHBQFLXYp5Nksh8U';
const SCORE_DELAY_MS = 1500;

function send(res: ServerResponse, status: number, body: unknown) {
  res.statusCode = status;
  res.setHeader('Content-Type', 'application/json');
  res.end(JSON.stringify(body));
}
function problem(res: ServerResponse, status: number, code: string, title: string) {
  res.statusCode = status;
  res.setHeader('Content-Type', 'application/problem+json');
  res.end(JSON.stringify({ type: `https://clearspeak.app/problems/${code}`, title, status, code, detail: null, instance: null, errors: [] }));
}
function readBody(req: IncomingMessage): Promise<Buffer> {
  return new Promise((resolve) => {
    const chunks: Buffer[] = [];
    req.on('data', (c: Buffer) => chunks.push(c));
    req.on('end', () => resolve(Buffer.concat(chunks)));
  });
}

interface Stored {
  attempt_id: string;
  item_id: string;
  at: number;
  n: number;
  result: S['ScoringResult'];
}

export function createPhase4Mock() {
  let version = 1;
  let attempts = new Map<string, Stored>(); // by client_attempt_id
  let byAttempt = new Map<string, Stored>();
  let devices = new Map<string, Record<string, unknown>>();
  let batches: { size: number; audio_parts: string[] }[] = [];
  let n = 100;
  let reminders = { enabled: false, local_time: '19:00' };

  const wav = (itemId: string) => toneWav(500, 300 + (PACK_ITEMS.findIndex((i) => i.id === itemId) + 1) * 60);

  function reset() {
    attempts = new Map();
    byAttempt = new Map();
    devices = new Map();
    reminders = { enabled: false, local_time: '19:00' };
    batches = [];
  }

  async function handle(req: IncomingMessage, res: ServerResponse, authed: boolean): Promise<boolean> {
    const url = new URL(req.url ?? '/', 'http://mock');
    const path = url.pathname;
    const m = req.method ?? 'GET';
    let match: RegExpExecArray | null;

    if (path === '/__mock/pack-version' && m === 'POST') {
      version++;
      res.statusCode = 204;
      res.end();
      return true;
    }
    if (path === '/__mock/reminders') {
      send(res, 200, reminders);
      return true;
    }
    if (path === '/__mock/devices') {
      send(res, 200, [...devices.values()]);
      return true;
    }
    if (path === '/__mock/batches') {
      send(res, 200, batches);
      return true;
    }
    if ((match = /^\/__mock\/pack-audio\/([^/.]+)\.wav$/.exec(path))) {
      res.setHeader('Content-Type', 'audio/wav');
      res.end(wav(match[1]));
      return true;
    }

    const mine =
      path === '/v1/drill-packs' ||
      path === '/v1/attempts/batch' ||
      path === '/v1/devices' ||
      path === '/v1/me/reminders' ||
      /^\/v1\/devices\/[^/]+$/.test(path) ||
      (/^\/v1\/attempts\/[^/]+$/.test(path) && m === 'GET' && byAttempt.has(path.split('/')[3]));
    if (path === '/v1/config' && m === 'GET') {
      send(res, 200, { oauth: { google: false, apple: false }, push: { web: true, web_push_public_key: VAPID_PUBLIC_KEY } });
      return true;
    }
    if (!mine) return false;
    if (!authed) {
      problem(res, 401, 'unauthenticated', 'Sign in required');
      return true;
    }

    if (path === '/v1/drill-packs' && m === 'GET') {
      const accent = url.searchParams.get('accent') === 'uk' ? 'uk' : 'us';
      const items = PACK_ITEMS.map((it) => ({
        ...it,
        reference_audio: [
          { accent, voice: 'mock', url: `/__mock/pack-audio/${it.id}.wav`, mime_type: 'audio/wav', duration_ms: 500, expires_at: new Date(Date.now() + 86_400_000).toISOString() },
        ],
      }));
      send(res, 200, {
        pack_id: 'pack-mock-1',
        version,
        created_at: new Date().toISOString(),
        items,
        audio: PACK_ITEMS.map((it) => {
          const bytes = wav(it.id);
          return { item_id: it.id, accent, url: `/__mock/pack-audio/${it.id}.wav`, sha256: createHash('sha256').update(bytes).digest('hex'), bytes: bytes.length };
        }),
        expires_at: new Date(Date.now() + 7 * 86_400_000).toISOString(),
      });
      return true;
    }

    if (path === '/v1/attempts/batch' && m === 'POST') {
      const raw = (await readBody(req)).toString('latin1');
      const meta = /name="attempts"[^\r\n]*\r\n(?:[^\r\n]+\r\n)*\r\n([^\r\n]*)/.exec(raw);
      let list: { client_attempt_id: string; item_id: string }[] = [];
      try {
        list = JSON.parse(meta?.[1] ?? '[]');
      } catch {
        /* handled below */
      }
      if (!list.length || list.length > 20) {
        problem(res, 400, 'bad_request', 'Between 1 and 20 attempts per batch');
        return true;
      }
      const parts = [...raw.matchAll(/name="(audio_[^"]+)"/g)].map((x) => x[1]);
      batches.push({ size: list.length, audio_parts: parts });
      const acks = list.map((a) => {
        let s = attempts.get(a.client_attempt_id);
        const it = BANK.find((b) => b.id === a.item_id);
        if (!s && it && parts.includes(`audio_${a.client_attempt_id}`)) {
          const id = randomUUID();
          s = { attempt_id: id, item_id: a.item_id, at: Date.now(), n: n++, result: synthResult(it, id, n) };
          attempts.set(a.client_attempt_id, s);
          byAttempt.set(id, s);
        }
        return s
          ? { client_attempt_id: a.client_attempt_id, attempt_id: s.attempt_id, status: 'uploaded' }
          : { client_attempt_id: a.client_attempt_id, attempt_id: randomUUID(), status: 'failed' };
      });
      send(res, 200, acks);
      return true;
    }

    if ((match = /^\/v1\/attempts\/([^/]+)$/.exec(path))) {
      const s = byAttempt.get(match[1]);
      if (!s) return false;
      const scored = Date.now() - s.at >= SCORE_DELAY_MS;
      send(res, 200, {
        id: s.attempt_id,
        item_id: s.item_id,
        session_id: null,
        status: scored ? 'scored' : 'scoring',
        created_at: new Date(s.at).toISOString(),
        updated_at: new Date().toISOString(),
        failure: null,
        result: scored ? s.result : null,
        feedback: [],
      });
      return true;
    }

    if (path === '/v1/me/reminders') {
      if (!authed) {
        problem(res, 401, 'unauthenticated', 'Sign in first');
        return true;
      }
      if (m === 'GET') {
        send(res, 200, reminders);
        return true;
      }
      if (m === 'PUT') {
        let body: { enabled?: unknown; local_time?: unknown } = {};
        try {
          body = JSON.parse((await readBody(req)).toString() || '{}');
        } catch {
          /* empty */
        }
        if (typeof body.enabled !== 'boolean' || !/^([01]\d|2[0-3]):[0-5]\d$/.test(String(body.local_time))) {
          problem(res, 422, 'validation_failed', 'enabled (boolean) and local_time (HH:MM) are required');
          return true;
        }
        reminders = { enabled: body.enabled, local_time: String(body.local_time) };
        send(res, 200, reminders);
        return true;
      }
    }
    if (path === '/v1/devices' && m === 'POST') {
      let body: Record<string, unknown> = {};
      try {
        body = JSON.parse((await readBody(req)).toString() || '{}');
      } catch {
        /* empty */
      }
      if (!['web', 'ios', 'android'].includes(String(body.platform)) || !(body.token || body.web_push_subscription)) {
        problem(res, 422, 'validation_failed', 'platform and token or web_push_subscription are required');
        return true;
      }
      const id = randomUUID();
      devices.set(id, { id, ...body });
      send(res, 201, { id, platform: body.platform });
      return true;
    }
    if ((match = /^\/v1\/devices\/([^/]+)$/.exec(path)) && m === 'DELETE') {
      if (!devices.delete(match[1])) problem(res, 404, 'not_found', 'No such device');
      else {
        res.statusCode = 204;
        res.end();
      }
      return true;
    }
    return false;
  }

  return { handle, reset };
}
