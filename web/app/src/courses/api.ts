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
  get: (id: string) => call(api.GET('/v1/courses/{course_id}', { params: { path: { course_id: id } } })),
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

/** The course to continue: one with progress and a next lesson, recommended first, then furthest along. */
export function continueCourse<T extends Pick<CourseSummary, 'recommended' | 'next_lesson_id' | 'lessons_completed' | 'progress_0_1'>>(courses: T[]): T | null {
  const open = courses.filter((c) => c.next_lesson_id && c.lessons_completed > 0);
  if (!open.length) return courses.find((c) => c.recommended && c.next_lesson_id) ?? null;
  return [...open].sort((a, b) => Number(b.recommended) - Number(a.recommended) || b.progress_0_1 - a.progress_0_1)[0];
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
