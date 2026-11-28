import { ApiError, api, call } from '../api/client';
import type { AttemptCreated } from '../api/types';
import type { UploadContentType } from '../recorder/mime';

const EXT: Record<UploadContentType, string> = { 'audio/webm': 'webm', 'audio/ogg': 'ogg', 'audio/wav': 'wav', 'audio/mp4': 'm4a' };

function retryable(e: unknown): boolean {
  return e instanceof ApiError && (e.code === 'network' || e.status >= 500);
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/**
 * POST /v1/attempts (multipart). Retries network errors and 5xx with the same Idempotency-Key, so a
 * retry never creates a second attempt. If the server answers 201 with a presigned target instead,
 * the audio is PUT there and upload-complete is called. `sessionId` ties the attempt to an engine
 * session or a placement (placement_id).
 */
export async function uploadAttempt(
  itemId: string,
  audio: Blob,
  contentType: UploadContentType,
  { retries = 2, backoffMs = 600, sessionId = null }: { retries?: number; backoffMs?: number; sessionId?: string | null } = {},
): Promise<AttemptCreated> {
  const key = crypto.randomUUID();
  const file = new Blob([audio], { type: contentType });
  let attempt = 0;
  for (;;) {
    try {
      const fd = new FormData();
      fd.append('item_id', itemId);
      if (sessionId) fd.append('session_id', sessionId);
      fd.append('audio', file, `attempt.${EXT[contentType]}`);
      const created = await call(
        api.POST('/v1/attempts', {
          params: { header: { 'Idempotency-Key': key } },
          body: {} as never,
          bodySerializer: () => fd,
        }),
      );
      if (created.upload) {
        const put = await fetch(created.upload.url, { method: 'PUT', headers: created.upload.headers, body: file }).catch(() => null);
        if (!put || !put.ok) throw new ApiError(put?.status ?? 0, put ? 'internal' : 'network', null);
        await call(api.POST('/v1/attempts/{attempt_id}/upload-complete', { params: { path: { attempt_id: created.attempt_id } } }));
      }
      return created;
    } catch (e) {
      if (attempt >= retries || !retryable(e)) throw e;
      await sleep(backoffMs * 2 ** attempt);
      attempt++;
    }
  }
}

export function getAttempt(id: string) {
  return call(api.GET('/v1/attempts/{attempt_id}', { params: { path: { attempt_id: id } } }));
}
