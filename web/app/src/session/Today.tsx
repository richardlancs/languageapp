import { useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { ProgressSummary, Streak } from '../api/types';
import { ErrorNotice, Spinner } from '../components/ui';
import { skillLabel } from '../practice/kinds';
import { progressApi, SESSION_BUDGET_S, sessionApi } from './api';

export function streakText(s: Streak): string {
  if (s.current_days === 0) return 'No streak yet. Practise today to start one.';
  const days = `${s.current_days}-day streak`;
  return s.practised_today ? `${days}. You've practised today.` : `${days}. Practise today to keep it going.`;
}

/** Home after onboarding: placement on first run, then today's session, streak and focus sounds. */
export function Today() {
  const nav = useNavigate();
  const [summary, setSummary] = useState<ProgressSummary | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    progressApi
      .summary()
      .then((s) => !cancelled && setSummary(s))
      .catch((e) => !cancelled && setLoadError(toApiError(e).code));
    return () => {
      cancelled = true;
    };
  }, []);

  async function start() {
    setStarting(true);
    setStartError(null);
    try {
      const s = await sessionApi.start();
      nav(`/session/${s.session_id}`);
    } catch (e) {
      setStartError(toApiError(e).code);
      setStarting(false);
    }
  }

  const minutes = Math.round(SESSION_BUDGET_S / 60);
  const startButton = (primary: boolean, label = `Start today's session (${minutes} min)`) => (
    <button type="button" className={`btn${primary ? ' primary' : ''}`} onClick={() => void start()} disabled={starting}>
      {starting ? 'Starting…' : label}
    </button>
  );

  return (
    <section aria-labelledby="today-h">
      <h1 id="today-h">Today</h1>
      {!summary && !loadError ? <Spinner label="Loading…" /> : null}
      {loadError ? <p className="muted">We couldn&apos;t load your progress just now. You can still start a session.</p> : null}

      {summary && !summary.placement_done ? (
        <div className="card hero-card">
          <h2>Find your focus sounds</h2>
          <p>A 3-minute check of how you say English sounds, so every session works on what helps you most.</p>
          <div className="actions">
            {startButton(false, 'Skip, start a session')}
            <Link className="btn primary" to="/placement">
              Start the 3-minute check
            </Link>
          </div>
        </div>
      ) : (
        <div className="card hero-card">
          <h2>{summary?.active_session_id ? 'Pick up where you left off' : `Your ${minutes}-minute session`}</h2>
          <p>The coach picks each exercise for you and tells you why.</p>
          <div className="actions">
            {summary?.active_session_id ? (
              <>
                {startButton(false, 'Start a new session')}
                <Link className="btn primary" to={`/session/${summary.active_session_id}`}>
                  Resume your session
                </Link>
              </>
            ) : (
              startButton(true)
            )}
          </div>
        </div>
      )}
      {startError ? <ErrorNotice code={startError} onRetry={() => void start()} /> : null}

      {summary ? (
        <>
          <p className="streak-line">
            <span aria-hidden="true">🔥</span> {streakText(summary.streak)}
          </p>
          {summary.due_reviews > 0 ? (
            <p className="muted">
              {summary.due_reviews} {summary.due_reviews === 1 ? 'sound is' : 'sounds are'} due for a quick review.
            </p>
          ) : null}
          {summary.focus_skills.length ? (
            <>
              <h2>Your focus sounds</h2>
              <ul className="row" style={{ listStyle: 'none', padding: 0 }} aria-label="Focus sounds">
                {summary.focus_skills.map((s) => (
                  <li key={s} className="badge v-unsure" lang="en">
                    {skillLabel(s)}
                  </li>
                ))}
              </ul>
            </>
          ) : null}
        </>
      ) : null}
      <p>
        <Link to="/progress">See your progress</Link> · <Link to="/practice">Practise anything</Link>
      </p>
    </section>
  );
}
