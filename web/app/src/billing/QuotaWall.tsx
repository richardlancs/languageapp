import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import { ApiError, api, call } from '../api/client';
import { errorCopy } from '../api/errorCopy';
import type { components } from '../api/schema';
import { formatDate } from '../i18n/i18n';
import { useT } from '../i18n/useT';

export type QuotaDetail = components['schemas']['QuotaDetail'];

/** The structured limit data of a `quota_exceeded` problem, if the error carries it. */
export function quotaOf(e: unknown): QuotaDetail | null {
  return e instanceof ApiError ? (e.problem?.quota ?? null) : null;
}

/** "Takes left" shows from this many remaining. */
export const TAKES_LEFT_FROM = 5;

/**
 * The daily-limit wall: localised copy and the reset as a local time, the same format as the
 * usage on /account/billing. The server's English sentence is never shown.
 */
export function QuotaWall({ quota, headingLevel = 2 }: { quota: QuotaDetail | null; headingLevel?: 2 | 3 }) {
  const { t } = useT();
  const copy = errorCopy('quota_exceeded');
  const H = headingLevel === 2 ? 'h2' : 'h3';
  const body =
    quota && quota.kind === 'attempts'
      ? t('error.quota_exceeded.bodyAt', { limit: quota.limit, time: formatDate(quota.resets_at, { timeStyle: 'short' }) })
      : copy.body;
  return (
    <div className="notice error" role="alert" data-error-code="quota_exceeded">
      <H>{copy.title}</H>
      <p>{body}</p>
      <div className="row">
        <Link className="btn primary" to="/pricing">
          {t('ui.error.seePlans')}
        </Link>
      </div>
    </div>
  );
}

/** Takes left today for a free account, or null while unknown, unlimited or not close yet. */
export function useTakesLeft(refreshKey: number): number | null {
  const [left, setLeft] = useState<number | null>(null);
  useEffect(() => {
    let off = false;
    call(api.GET('/v1/billing/entitlements'))
      .then((s) => {
        if (off) return;
        const u = s.usage.find((x) => x.kind === 'attempts');
        setLeft(u && u.limit !== null ? Math.max(0, u.limit - u.used) : null);
      })
      .catch(() => !off && setLeft(null));
    return () => {
      off = true;
    };
  }, [refreshKey]);
  return left !== null && left <= TAKES_LEFT_FROM ? left : null;
}

/** "3 takes left today", from 5 left down to 0. Nothing for unlimited plans. */
export function TakesLeft({ refreshKey }: { refreshKey: number }) {
  const { t } = useT();
  const left = useTakesLeft(refreshKey);
  if (left === null) return null;
  return (
    <p className="muted center" role="status" data-testid="takes-left">
      {t('billing.takesLeft', { count: left })}
    </p>
  );
}
