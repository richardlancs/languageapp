import { useEffect, useState } from 'react';
import { api, call, toApiError } from '../api/client';
import type { DsarJob, Me } from '../api/types';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice } from '../components/ui';
import { formatDate } from '../i18n/i18n';
import { useT } from '../i18n/useT';

/**
 * The only screen of the app while the account's deletion is scheduled (7-day grace period).
 * The server accepts just `GET /v1/me`, `GET /v1/me/dsar` and the cancel call for such a session.
 */
export function DeletionPending({ me }: { me: Me }) {
  const { t } = useT();
  const { refresh, logout } = useAuth();
  const [job, setJob] = useState<DsarJob | null | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const date = me.deletion_scheduled_for
    ? formatDate(me.deletion_scheduled_for, { dateStyle: 'medium', timeStyle: 'short' })
    : '';

  useEffect(() => {
    let off = false;
    call(api.GET('/v1/me/dsar'))
      .then((r) => !off && setJob(r.jobs.find((j) => j.kind === 'delete' && j.status === 'scheduled') ?? null))
      .catch((e) => !off && (setJob(null), setError(toApiError(e).code)));
    return () => {
      off = true;
    };
  }, []);

  async function cancel() {
    if (!job) return;
    setBusy(true);
    setError(null);
    try {
      await call(api.POST('/v1/me/dsar/{job_id}/cancel', { params: { path: { job_id: job.id } } }));
      // The account is whole again: the app takes over once `me` has no deletion date.
      await refresh();
    } catch (e) {
      setError(toApiError(e).code);
      setBusy(false);
    }
  }

  return (
    <main id="main" className="shell-main" tabIndex={-1} style={{ maxWidth: 560, margin: '0 auto', padding: '32px 16px' }}>
      <section aria-labelledby="pend-h" data-testid="deletion-pending">
        <h1 id="pend-h">{t('privacy.pending.title')}</h1>
        <p className="lead">{t('privacy.pending.body', { date })}</p>
        {error ? <ErrorNotice code={error} /> : null}
        <div className="row">
          <button type="button" className="btn primary" disabled={busy || !job} onClick={() => void cancel()}>
            {t('privacy.cancelDelete')}
          </button>
          <button type="button" className="btn" onClick={() => void logout()}>
            {t('account.logOut')}
          </button>
        </div>
      </section>
    </main>
  );
}
