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

export const sessionApi = {
  start: (time_budget_s = SESSION_BUDGET_S) =>
    call(
      api.POST('/v1/sessions', {
        params: { header: { 'Idempotency-Key': crypto.randomUUID() } },
        body: { kind: 'practice', time_budget_s, focus_skills: [] },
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
  activity: (days = 28) => call(api.GET('/v1/progress/activity', { params: { query: { days, tz: timezone() } } })),
  history: (skillId: string, days = 30) =>
    call(api.GET('/v1/progress/skills/{skill_id}/history', { params: { path: { skill_id: skillId }, query: { days, tz: timezone() } } })),
};
