import { useCallback, useState } from 'react';
import { useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import { coursesApi, type SessionLesson } from './api';
import { withViewTransition } from './viewTransition';

/** Navigation state a lesson session reads before its first request returns. */
export interface LessonNavState {
  lesson: SessionLesson;
  courseTitle?: string;
}

/**
 * POST /v1/lessons/{id}/start, then open the session. With `transition`, the route change runs
 * in a View Transition so the lesson bar carries over (see viewTransition.ts).
 */
export function useStartLesson() {
  const nav = useNavigate();
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const start = useCallback(
    async (lessonId: string, opts: { courseTitle?: string; transition?: boolean } = {}) => {
      setBusy(lessonId);
      setError(null);
      try {
        const s = await coursesApi.startLesson(lessonId);
        const state: LessonNavState | undefined = s.lesson ? { lesson: s.lesson, courseTitle: opts.courseTitle } : undefined;
        const go = () => nav(`/session/${s.session_id}`, { state });
        if (opts.transition) withViewTransition(go);
        else go();
      } catch (e) {
        setError(toApiError(e).code);
        setBusy(null);
      }
    },
    [nav],
  );
  return { start, busy, error, clearError: () => setError(null) };
}
