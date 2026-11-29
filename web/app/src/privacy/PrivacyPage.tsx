import { useEffect, useId, useState, type FormEvent } from 'react';
import { api, call, toApiError } from '../api/client';
import type { DsarJob } from '../api/types';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { formatDate, formatNumber } from '../i18n/i18n';
import { useT } from '../i18n/useT';

const when = (s: string | null) => (s ? formatDate(s, { dateStyle: 'medium', timeStyle: 'short' }) : '');

export function JobRow({ job, onCancel }: { job: DsarJob; onCancel?: (id: string) => void }) {
  const { t } = useT();
  return (
    <li className="card" data-kind={job.kind} data-status={job.status}>
      <strong>{t(`privacy.kind.${job.kind}`)}</strong> · {t(`privacy.status.${job.status}`)}
      <div className="muted">{t('privacy.requestedAt', { date: when(job.requested_at) })}</div>
      {job.kind === 'delete' && job.status === 'scheduled' && job.scheduled_for ? (
        <div>{t('privacy.deleteOn', { date: when(job.scheduled_for) })}</div>
      ) : null}
      {job.kind === 'export' && job.status === 'ready' ? (
        <div className="row" style={{ marginTop: 8 }}>
          <a className="btn primary small" href={`/v1/me/dsar/${job.id}/download`}>
            {t('privacy.download')}
          </a>
          <span className="muted">
            {job.size_bytes !== null ? t('privacy.size', { mb: formatNumber(job.size_bytes / 1_048_576, { maximumFractionDigits: 1 }) }) : null}
            {job.expires_at ? ` · ${t('privacy.expires', { date: when(job.expires_at) })}` : null}
          </span>
        </div>
      ) : null}
      {job.kind === 'delete' && job.status === 'scheduled' && onCancel ? (
        <button type="button" className="btn small" style={{ marginTop: 8 }} onClick={() => onCancel(job.id)}>
          {t('privacy.cancelDelete')}
        </button>
      ) : null}
    </li>
  );
}

/** /account/privacy: export everything, or ask for deletion (7-day grace, cancellable). */
export function PrivacyPage() {
  const { t } = useT();
  const { refresh } = useAuth();
  const id = useId();
  const [jobs, setJobs] = useState<DsarJob[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<'export' | 'delete' | null>(null);
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [scheduled, setScheduled] = useState<DsarJob | null>(null);

  useEffect(() => {
    let off = false;
    call(api.GET('/v1/me/dsar'))
      .then((r) => !off && setJobs(r.jobs))
      .catch((e) => !off && (setJobs([]), setError(toApiError(e).code)));
    return () => {
      off = true;
    };
  }, []);

  async function requestExport() {
    setBusy('export');
    setError(null);
    try {
      const job = await call(api.POST('/v1/me/dsar', { body: { kind: 'export', password: null }, headers: { 'Idempotency-Key': crypto.randomUUID() } }));
      setJobs((j) => [job, ...(j ?? []).filter((x) => x.id !== job.id)]);
    } catch (e) {
      setError(toApiError(e).code);
    } finally {
      setBusy(null);
    }
  }

  async function requestDelete(e: FormEvent) {
    e.preventDefault();
    if (!confirm) {
      setFormError(t('privacy.delete.confirmRequired'));
      return;
    }
    setFormError(null);
    setBusy('delete');
    setError(null);
    try {
      const job = await call(
        api.POST('/v1/me/dsar', { body: { kind: 'delete', password: password || null }, headers: { 'Idempotency-Key': crypto.randomUUID() } }),
      );
      setScheduled(job);
      setPassword('');
      // The server signs the learner out everywhere.
      void refresh().catch(() => undefined);
    } catch (err) {
      setError(toApiError(err).code);
    } finally {
      setBusy(null);
    }
  }

  async function cancel(jobId: string) {
    setError(null);
    try {
      const job = await call(api.POST('/v1/me/dsar/{job_id}/cancel', { params: { path: { job_id: jobId } } }));
      setJobs((j) => (j ?? []).map((x) => (x.id === job.id ? job : x)));
    } catch (e) {
      setError(toApiError(e).code);
    }
  }

  if (scheduled) {
    return (
      <section aria-labelledby="priv-h">
        <h1 id="priv-h">{t('privacy.title')}</h1>
        <div className="notice" role="status" data-testid="delete-scheduled">
          <h2 style={{ marginTop: 0 }}>{t('privacy.delete.scheduledTitle')}</h2>
          <p>{t('privacy.delete.scheduledBody', { date: when(scheduled.scheduled_for) })}</p>
        </div>
      </section>
    );
  }

  const openExport = jobs?.some((j) => j.kind === 'export' && (j.status === 'queued' || j.status === 'running'));
  return (
    <section aria-labelledby="priv-h">
      <h1 id="priv-h">{t('privacy.title')}</h1>
      <p className="lead">{t('privacy.lead')}</p>
      {error ? <ErrorNotice code={error} /> : null}

      <h2>{t('privacy.export.title')}</h2>
      <p>{t('privacy.export.body')}</p>
      <button type="button" className="btn primary" disabled={busy !== null || openExport} onClick={() => void requestExport()}>
        {busy === 'export' ? t('privacy.export.requesting') : t('privacy.export.button')}
      </button>

      <h2>{t('privacy.jobs')}</h2>
      {jobs === null ? (
        <PageSkeleton label={t('shell.loading')} />
      ) : jobs.length === 0 ? (
        <p className="muted">{t('privacy.noJobs')}</p>
      ) : (
        <ul style={{ listStyle: 'none', padding: 0 }} aria-label={t('privacy.jobs')}>
          {jobs.map((j) => (
            <JobRow key={j.id} job={j} onCancel={(jid) => void cancel(jid)} />
          ))}
        </ul>
      )}

      <h2>{t('privacy.delete.title')}</h2>
      <form className="card stack" onSubmit={(e) => void requestDelete(e)} aria-describedby={`${id}-d`}>
        <p id={`${id}-d`} style={{ margin: 0 }}>
          {t('privacy.delete.body')}
        </p>
        <label htmlFor={`${id}-p`}>{t('privacy.delete.password')}</label>
        <input id={`${id}-p`} type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
        <span className="muted">{t('privacy.delete.passwordHint')}</span>
        <label className="row" style={{ alignItems: 'flex-start' }}>
          <input type="checkbox" checked={confirm} onChange={(e) => setConfirm(e.target.checked)} />
          <span>{t('privacy.delete.confirm')}</span>
        </label>
        {formError ? (
          <p role="alert" style={{ color: 'var(--color-verdict-miss)', margin: 0 }}>
            {formError}
          </p>
        ) : null}
        <button type="submit" className="btn" disabled={busy !== null}>
          {busy === 'delete' ? t('privacy.delete.requesting') : t('privacy.delete.button')}
        </button>
      </form>
    </section>
  );
}
