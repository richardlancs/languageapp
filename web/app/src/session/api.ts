import { api, call } from '../api/client';

/** IANA zone for day boundaries (streaks, daily points); UTC if the browser has none. */
export function timezone(): string {
  try {
    const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
    return tz && /^[A-Za-z_]+(\/[A-Za-z0-9_+-]+)*$/.test(tz) ? tz : 'UTC';
  } catch {
    return 'UTC';
  }
}

/** The guided session length (P2-FE-1). */
export const SESSION_BUDGET_S = 600;
/** A quick review of the sounds that are due. */
export const REVIEW_BUDGET_S = 120;
/** A short practice on one focus sound, started from its tile on Today. */
export const SOUND_BUDGET_S = 180;

export const sessionApi = {
  start: (time_budget_s = SESSION_BUDGET_S) =>
    call(
      api.POST('/v1/sessions', {
        params: { header: { 'Idempotency-Key': crypto.randomUUID() } },
        body: { kind: 'practice', time_budget_s, focus_skills: [] },
      }),
    ),
  /** A session of a given kind: `review` for due reviews, or practice narrowed to up to 3 sounds. */
  startWith: ({ kind = 'practice', time_budget_s = SESSION_BUDGET_S, focus_skills = [] }: { kind?: 'practice' | 'review'; time_budget_s?: number; focus_skills?: string[] }) =>
    call(
      api.POST('/v1/sessions', {
        params: { header: { 'Idempotency-Key': crypto.randomUUID() } },
        body: { kind, time_budget_s, focus_skills: focus_skills.slice(0, 3) },
      }),
    ),
  get: (id: string) => call(api.GET('/v1/sessions/{session_id}', { params: { path: { session_id: id } } })),
  next: (id: string) => call(api.GET('/v1/sessions/{session_id}/next', { params: { path: { session_id: id } } })),
  skip: (id: string) => call(api.POST('/v1/sessions/{session_id}/skip', { params: { path: { session_id: id } } })),
  end: (id: string) => call(api.POST('/v1/sessions/{session_id}/end', { params: { path: { session_id: id } } })),
};

export const placementApi = {
  start: () => call(api.POST('/v1/placement', { params: { header: { 'Idempotency-Key': crypto.randomUUID() } } })),
  get: (id: string) => call(api.GET('/v1/placement/{placement_id}', { params: { path: { placement_id: id } } })),
  answer: (id: string, attemptId: string) =>
    call(api.POST('/v1/placement/{placement_id}/answers', { params: { path: { placement_id: id } }, body: { attempt_id: attemptId } })),
};

export const progressApi = {
  summary: () => call(api.GET('/v1/progress/summary', { params: { query: { tz: timezone() } } })),
  skills: () => call(api.GET('/v1/progress/skills')),
  /** The latest read-aloud takes, newest first (dashboard plan P2-10). */
  recent: (limit = 3) => call(api.GET('/v1/me/recent-attempts', { params: { query: { limit } } })),
  activity: (days = 28) => call(api.GET('/v1/progress/activity', { params: { query: { days, tz: timezone() } } })),
  history: (skillId: string, days = 30) =>
    call(api.GET('/v1/progress/skills/{skill_id}/history', { params: { path: { skill_id: skillId }, query: { days, tz: timezone() } } })),
};
