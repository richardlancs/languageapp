import createClient, { type Middleware } from 'openapi-fetch';
import type { paths } from './schema';
import type { ErrorCode, Problem } from './types';

const UNSAFE = new Set(['POST', 'PUT', 'PATCH', 'DELETE']);

export function readCookie(name: string): string | null {
  if (typeof document === 'undefined') return null;
  for (const part of document.cookie.split(';')) {
    const i = part.indexOf('=');
    if (i > 0 && part.slice(0, i).trim() === name) return decodeURIComponent(part.slice(i + 1).trim());
  }
  return null;
}

/** Double-submit CSRF: echo the readable `cs_csrf` cookie on unsafe methods. */
export const csrfMiddleware: Middleware = {
  onRequest({ request }) {
    if (UNSAFE.has(request.method)) {
      const token = readCookie('cs_csrf');
      if (token) request.headers.set('X-CSRF-Token', token);
    }
    return request;
  },
};

export const api = createClient<paths>({
  baseUrl: typeof location !== 'undefined' ? location.origin : 'http://localhost',
  credentials: 'include',
});
api.use(csrfMiddleware);

/**
 * Codes produced on the client, in addition to the API's ErrorCode. `network` is a failed fetch (or a
 * browser that reports it is offline); `realtime_unavailable` is the live /v1/ws socket being refused,
 * blocked or closed while the browser is online.
 */
export type ClientErrorCode = 'network' | 'realtime_unavailable' | 'mic_denied' | 'mic_unavailable' | 'mic_not_supported' | 'recording_failed';
export type AnyErrorCode = ErrorCode | ClientErrorCode;

export class ApiError extends Error {
  readonly status: number;
  readonly code: AnyErrorCode;
  readonly problem: Problem | null;
  readonly retryAfterS: number | null;

  constructor(status: number, code: AnyErrorCode, problem: Problem | null, retryAfterS: number | null = null) {
    super(problem?.detail ?? problem?.title ?? code);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.problem = problem;
    this.retryAfterS = retryAfterS;
  }

  fieldError(pointer: string): string | null {
    return this.problem?.errors.find((e) => e.pointer === pointer)?.detail ?? null;
  }
}

function isProblem(x: unknown): x is Problem {
  return typeof x === 'object' && x !== null && 'code' in x && 'status' in x;
}

/** Turn an openapi-fetch result into data or a thrown ApiError. */
export async function call<T>(p: Promise<{ data?: T; error?: unknown; response: Response }>): Promise<T> {
  let r: { data?: T; error?: unknown; response: Response };
  try {
    r = await p;
  } catch {
    throw new ApiError(0, 'network', null);
  }
  if (r.response.ok) return r.data as T;
  const retry = Number(r.response.headers.get('Retry-After'));
  const problem = isProblem(r.error) ? r.error : null;
  let code: AnyErrorCode = problem?.code ?? (r.response.status === 401 ? 'unauthenticated' : 'internal');
  // A malformed id in the path ("/courses/nope") is a 400 from the server, but to the learner it is a
  // link to something that does not exist. Form-validation 400s (`validation_failed`) are untouched.
  if (r.response.status === 400 && code === 'bad_request' && /^path parameter/i.test(problem?.detail ?? '')) code = 'not_found';
  throw new ApiError(r.response.status, code, problem, Number.isFinite(retry) && retry > 0 ? retry : null);
}

export function toApiError(e: unknown): ApiError {
  return e instanceof ApiError ? e : new ApiError(0, 'internal', null);
}
