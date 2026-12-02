import { api, call } from '../api/client';
import type { components } from '../api/schema';

type S = components['schemas'];
export type CourseSummary = S['CourseSummary'];
export type CourseDetail = S['CourseDetail'];
export type Lesson = S['Lesson'];
export type LessonStatus = S['LessonStatus'];
export type SessionLesson = S['SessionLesson'];
export type LessonOutcome = S['LessonOutcome'];
export type StreakChange = S['StreakChange'];
export type PracticeWord = S['PracticeWord'];
export type PracticeReason = S['PracticeReason'];

/** API 1.4: courses, lessons (run as sessions) and the practice-words engine. */
export const coursesApi = {
  list: () => call(api.GET('/v1/courses')).then((r) => r.courses),
  get: (id: string, signal?: AbortSignal) => call(api.GET('/v1/courses/{course_id}', { params: { path: { course_id: id } }, signal })),
  startLesson: (id: string) =>
    call(
      api.POST('/v1/lessons/{lesson_id}/start', {
        params: { path: { lesson_id: id }, header: { 'Idempotency-Key': crypto.randomUUID() } },
      }),
    ),
  practiceWords: (limit = 5) => call(api.GET('/v1/me/practice-words', { params: { query: { limit } } })).then((r) => r.words),
};

/** Recommended first, then For you, then the rest in server order. */
export function orderCourses<T extends Pick<CourseSummary, 'recommended' | 'kind'>>(courses: T[]): T[] {
  const rank = (c: T) => (c.recommended ? 0 : c.kind === 'generated' ? 1 : 2);
  return courses.map((c, i) => [c, i] as const).sort((a, b) => rank(a[0]) - rank(b[0]) || a[1] - b[1]).map(([c]) => c);
}

const activityMs = (c: Pick<CourseSummary, 'last_activity_at'>) => (c.last_activity_at ? Date.parse(c.last_activity_at) : -Infinity);

/**
 * The course to continue: the one the learner last worked on (latest `last_activity_at`, ties to
 * the one further along) that still has a lesson to do. With no activity anywhere, the recommended one.
 */
export function continueCourse<T extends Pick<CourseSummary, 'recommended' | 'next_lesson_id' | 'progress_0_1' | 'last_activity_at'>>(courses: T[]): T | null {
  const open = courses.filter((c) => c.next_lesson_id && c.last_activity_at);
  if (!open.length) return courses.find((c) => c.recommended && c.next_lesson_id) ?? null;
  return [...open].sort((a, b) => activityMs(b) - activityMs(a) || b.progress_0_1 - a.progress_0_1)[0];
}

export interface CoursePlan<T> {
  /** The course to continue (worked on last), or for a new learner the recommended one. */
  primary: T | null;
  /** True when `primary` is a course the learner has started. */
  resuming: boolean;
  /** The recommended course, when it is not `primary`. */
  recommended: T | null;
  /** Other courses with at least one lesson completed, worked on last first. */
  inProgress: T[];
  /** Everything else, in server order. */
  more: T[];
}

/**
 * One selection for Today and Courses, so the two pages always agree on what to continue,
 * what is recommended next and what counts as in progress (at least one lesson completed).
 */
export function planCourses<
  T extends Pick<CourseSummary, 'id' | 'recommended' | 'kind' | 'next_lesson_id' | 'progress_0_1' | 'last_activity_at' | 'lessons_completed'>,
>(courses: T[]): CoursePlan<T> {
  const ordered = orderCourses(courses);
  const resume = continueCourse(ordered.filter((c) => c.lessons_completed > 0));
  const primary = resume ?? ordered.find((c) => c.recommended) ?? ordered[0] ?? null;
  const recommended = ordered.find((c) => c.recommended && c.id !== primary?.id && c.next_lesson_id) ?? null;
  const taken = new Set([primary?.id, recommended?.id]);
  const inProgress = ordered
    .filter((c) => !taken.has(c.id) && c.lessons_completed > 0)
    .sort((a, b) => activityMs(b) - activityMs(a) || b.progress_0_1 - a.progress_0_1);
  const more = ordered.filter((c) => !taken.has(c.id) && c.lessons_completed === 0);
  return { primary, resuming: !!resume, recommended, inProgress, more };
}

/** A learner with no completed lesson anywhere gets the welcome layout on Today. */
export function isNewLearner(courses: Pick<CourseSummary, 'lessons_completed'>[]): boolean {
  return courses.every((c) => c.lessons_completed === 0);
}

/** 1-based lesson number from a lesson id (`r-and-l-2` -> 2). */
export function lessonNumber(lessonId: string): number {
  const m = /-(\d+)$/.exec(lessonId);
  return m ? Number(m[1]) : 1;
}

/** Course ids are short slugs (`r-and-l`). Anything else cannot exist: treat it as not found without asking the server. */
export function isCourseId(id: string): boolean {
  return /^[a-z0-9][a-z0-9_-]{0,63}$/i.test(id);
}
