import { useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { ProgressSummary, Streak } from '../api/types';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { skillLabel } from '../practice/kinds';
import { progressApi, SESSION_BUDGET_S, sessionApi } from './api';
import { streakNotes } from '../progress/streakNotes';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { Icon } from '../components/Icon';

export function streakText(s: Streak): string {
  if (s.current_days === 0) return t('today.streak.none');
  return s.practiced_today ? t('today.streak.done', { days: s.current_days }) : t('today.streak.keep', { days: s.current_days });
}

/** Home after onboarding: placement on first run, then today's session, streak and focus sounds. */
export function Today() {
  useT();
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
  const startButton = (primary: boolean, label = t('today.start', { minutes })) => (
    <button type="button" className={`btn${primary ? ' primary' : ''}`} onClick={() => void start()} disabled={starting}>
      {starting ? t('today.starting') : label}
    </button>
  );

  return (
    <section aria-labelledby="today-h">
      <h1 id="today-h">{t('nav.today')}</h1>
      {!summary && !loadError ? <PageSkeleton label={t('shell.loading')} /> : null}
      {loadError ? <p className="muted">{t('today.loadError')}</p> : null}

      {summary && !summary.placement_done ? (
        <div className="card hero-card">
          <h2>{t('today.placement.title')}</h2>
          <p>{t('today.placement.body')}</p>
          <div className="actions">
            {startButton(false, t('today.placement.skip'))}
            <Link className="btn primary" to="/placement">
              {t('today.placement.start')}
            </Link>
          </div>
        </div>
      ) : (
        <div className="card hero-card">
          <h2>{summary?.active_session_id ? t('today.resume.title') : t('today.session.title', { minutes })}</h2>
          <p>{t('today.session.body')}</p>
          <div className="actions">
            {summary?.active_session_id ? (
              <>
                {startButton(false, t('today.session.new'))}
                <Link className="btn primary" to={`/session/${summary.active_session_id}`}>
                  {t('today.resume.button')}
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
            <Icon name="streak" /> {streakText(summary.streak)}
          </p>
          {streakNotes(summary.streak).map((n) => (
            <p key={n} className="muted streak-note">
              {n}
            </p>
          ))}
          {summary.due_reviews > 0 ? (
            <p className="muted">
              {t('today.due', { count: summary.due_reviews })}
            </p>
          ) : null}
          {summary.focus_skills.length ? (
            <>
              <h2>{t('today.focus.title')}</h2>
              <ul className="row" style={{ listStyle: 'none', padding: 0 }} aria-label={t('today.focus.label')}>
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
        <Link to="/progress">{t('today.link.progress')}</Link> · <Link to="/practice">{t('today.link.practice')}</Link>
      </p>
    </section>
  );
}
