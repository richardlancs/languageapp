import { useEffect, useRef } from 'react';

/**
 * Runs `retry` once when the browser reports it is back online (the `online` event), while `waiting`
 * is true. For a take that could not be sent because the connection dropped: the screen sends it
 * again by itself, and whatever "you seem to be offline" message it showed goes away because the
 * resend starts a new submit state. If the browser is already online when `waiting` turns true
 * (the failure was a one-off), nothing happens: the learner still has the normal retry button.
 */
export function useRetryWhenOnline(waiting: boolean, retry: () => void) {
  const latest = useRef(retry);
  useEffect(() => {
    latest.current = retry;
  });
  useEffect(() => {
    if (!waiting) return;
    const onOnline = () => latest.current();
    window.addEventListener('online', onOnline, { once: true });
    return () => window.removeEventListener('online', onOnline);
  }, [waiting]);
}
