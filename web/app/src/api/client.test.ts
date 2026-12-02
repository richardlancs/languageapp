import { describe, expect, it } from 'vitest';
import { ApiError, call, csrfMiddleware, readCookie } from './client';

describe('api client', () => {
  it('echoes cs_csrf as X-CSRF-Token on unsafe methods only', async () => {
    document.cookie = 'cs_csrf=abc123; path=/';
    expect(readCookie('cs_csrf')).toBe('abc123');
    const run = async (method: string) => {
      const req = new Request('http://localhost/v1/me', { method });
      const out = (await csrfMiddleware.onRequest!({ request: req } as never)) as Request;
      return out.headers.get('X-CSRF-Token');
    };
    expect(await run('POST')).toBe('abc123');
    expect(await run('PATCH')).toBe('abc123');
    expect(await run('GET')).toBeNull();
  });

  it('turns problem+json into ApiError with the stable code', async () => {
    const problem = { type: 't', title: 'No speech', status: 422, code: 'audio_silent', detail: 'd', instance: null, errors: [] };
    const err = await call(Promise.resolve({ error: problem, response: new Response(null, { status: 422 }) })).catch((e) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 422, code: 'audio_silent' });
  });

  it('a thrown fetch is a network error; Retry-After is read', async () => {
    await expect(call(Promise.reject(new TypeError('fail')))).rejects.toMatchObject({ code: 'network' });
    const res = new Response(null, { status: 429, headers: { 'Retry-After': '3' } });
    await expect(call(Promise.resolve({ error: { code: 'rate_limited', status: 429 }, response: res }))).rejects.toMatchObject({
      code: 'rate_limited',
      retryAfterS: 3,
    });
  });

  it('reads a 400 for a malformed path id as not found, but keeps other 400s', async () => {
    const mk = (code: string, detail: string) => ({ code, status: 400, detail, errors: [] });
    const res = () => new Response(null, { status: 400 });
    await expect(call(Promise.resolve({ error: mk('bad_request', 'Path parameter must be a UUID.'), response: res() }))).rejects.toMatchObject({
      status: 400,
      code: 'not_found',
    });
    await expect(call(Promise.resolve({ error: mk('bad_request', 'Request body is not valid JSON.'), response: res() }))).rejects.toMatchObject({
      code: 'bad_request',
    });
    await expect(call(Promise.resolve({ error: mk('validation_failed', 'Path parameter x'), response: res() }))).rejects.toMatchObject({
      code: 'validation_failed',
    });
  });
});
