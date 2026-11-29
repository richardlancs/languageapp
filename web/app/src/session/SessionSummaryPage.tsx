import { useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router';
import { toApiError } from '../api/client';
import type { SessionSummary, Streak } from '../api/types';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { skillLabel } from '../practice/kinds';
import { progressApi, sessionApi } from './api';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { Icon } from '../components/Icon';

export function formatDuration(s: number): string {
  const m = Math.floor(s / 60);
  const r = s % 60;
  if (m === 0) return t('summary.duration.s', { s: r });
  return r ? t('summary.duration.ms', { m, s: r }) : t('summary.duration.m', { m });
}

const pct = (p: number) => Math.round(p * 100);

export function SummaryView({ summary, streak }: { summary: SessionSummary; streak: Streak | null }) {
  useT();
  const h1 = useRef<HTMLHeadingElement>(null);
  useEffect(() => h1.current?.focus(), []);
  const gains = summary.mastery_changes.filter((c) => c.p_after > c.p_before);
  return (
    <section aria-labelledby="sum-h">
      <h1 id="sum-h" ref={h1} tabIndex={-1}>
        {summary.items_completed > 0 ? t('summary.title.done') : t('summary.title.ended')}
      </h1>
      <p className="lead">
        {summary.items_completed > 0
          ? gains.length
            ? t('summary.lead.gains', { count: gains.length })
            : t('summary.lead.noGains')
          : t('summary.lead.none')}
      </p>
      <dl className="stat-tiles">
        <div className="card">
          <dt>{t('summary.takes')}</dt>
          <dd>{summary.items_completed}</dd>
        </div>
        <div className="card">
          <dt>{t('summary.time')}</dt>
          <dd>{formatDuration(summary.duration_s)}</dd>
        </div>
        <div className="card">
          <dt>{t('summary.average')}</dt>
          <dd>{summary.average_overall_0_100 ?? '–'}</dd>
        </div>
        {streak ? (
          <div className="card">
            <dt>{t('summary.streak')}</dt>
            <dd>
              <Icon name="streak" />{' '}
              {t('summary.days', { count: streak.current_days })}
            </dd>
          </div>
        ) : null}
      </dl>
      {summary.mastery_changes.length ? (
        <>
          <h2>{t('summary.changed')}</h2>
          <ul className="stack" style={{ listStyle: 'none', padding: 0 }} aria-label={t('summary.changesLabel')}>
            {summary.mastery_changes.map((c) => {
              const d = pct(c.p_after) - pct(c.p_before);
              const word = d > 0 ? t('summary.up') : d < 0 ? t('summary.down') : t('summary.noChange');
              return (
                <li key={c.skill_id} className="card row spread">
                  <strong lang="en">{skillLabel(c.skill_id)}</strong>
                  <span>
                    {pct(c.p_before)}% → {pct(c.p_after)}%{' '}
                    <span className={`badge ${d > 0 ? 'v-good' : 'v-unsure'}`}>
                      <Icon name={d > 0 ? 'trend-up' : d < 0 ? 'trend-down' : 'trend-flat'} /> {word}
                      {d !== 0 ? ` ${Math.abs(d)}` : ''}
                    </span>
                  </span>
                </li>
              );
            })}
          </ul>
        </>
      ) : null}
      <div className="actions">
        <Link className="btn" to="/today">
          {t('summary.doneToday')}
        </Link>
        <Link className="btn primary" to="/progress">
          {t('today.link.progress')}
        </Link>
      </div>
    </section>
  );
}

/** POST /v1/sessions/{id}/end is idempotent, so the summary survives a reload. */
export function SessionSummaryPage() {
  const { sessionId = '' } = useParams();
  const [summary, setSummary] = useState<SessionSummary | null>(null);
  const [streak, setStreak] = useState<Streak | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cancelled = false;
    sessionApi
      .end(sessionId)
      .then((s) => !cancelled && setSummary(s))
      .catch((e) => !cancelled && setError(toApiError(e).code));
    progressApi
      .summary()
      .then((p) => !cancelled && setStreak(p.streak))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [sessionId, attempt]);

  if (error)
    return (
      <ErrorNotice
        code={error}
        onRetry={() => {
          setError(null);
          setAttempt((n) => n + 1);
        }}
      />
    );
  if (!summary) return <PageSkeleton label={t('summary.loading')} />;
  return <SummaryView summary={summary} streak={streak} />;
}
