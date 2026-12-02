import { useId, type ReactNode } from 'react';
import { Link } from 'react-router';
import { errorCopy, micFixSteps } from '../api/errorCopy';
import { QuotaWall, type QuotaDetail } from '../billing/QuotaWall';
import { useT } from '../i18n/useT';

export function Steps({ current, total }: { current: number; total: number }) {
  const { t } = useT();
  return (
    <div className="steps" role="img" aria-label={t('ui.steps', { current, total })}>
      {Array.from({ length: total }, (_, i) => (
        <span key={i} className={i < current ? 'on' : undefined} />
      ))}
    </div>
  );
}

export interface Option<T extends string> {
  value: T;
  label: ReactNode;
  sub?: ReactNode;
  lang?: string;
}

/** Native radio inputs styled as cards: arrow keys, Space and labels work for free. */
export function RadioCards<T extends string>({
  legend,
  name,
  options,
  value,
  onChange,
  legendHidden,
}: {
  legend: string;
  name: string;
  options: Option<T>[];
  value: T | null;
  onChange: (v: T) => void;
  legendHidden?: boolean;
}) {
  return (
    <fieldset style={{ border: 0, padding: 0, margin: 0 }}>
      <legend className={legendHidden ? 'visually-hidden' : undefined} style={legendHidden ? undefined : { fontWeight: 650, marginBottom: 8 }}>
        {legend}
      </legend>
      <div className="options">
        {options.map((o) => (
          <label key={o.value} className="opt">
            <input
              type="radio"
              className="visually-hidden"
              name={name}
              value={o.value}
              checked={value === o.value}
              onChange={() => onChange(o.value)}
            />
            <span className="native" lang={o.lang}>
              {o.label}
            </span>
            {o.sub ? <span className="en">{o.sub}</span> : null}
          </label>
        ))}
      </div>
    </fieldset>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  description,
  locked,
}: {
  checked: boolean;
  onChange?: (v: boolean) => void;
  label: ReactNode;
  description: ReactNode;
  locked?: boolean;
}) {
  const id = useId();
  const { t } = useT();
  return (
    <div className="card consent-row">
      <div>
        <strong id={`${id}-l`}>{label}</strong>
        <div className="muted" id={`${id}-d`}>
          {description}
        </div>
      </div>
      <div className="stack" style={{ justifyItems: 'center', gap: 4 }}>
        <button
          type="button"
          className="switch"
          role="switch"
          aria-checked={checked}
          aria-disabled={locked || undefined}
          aria-labelledby={`${id}-l`}
          aria-describedby={`${id}-d ${id}-s`}
          onClick={() => {
            if (!locked) onChange?.(!checked);
          }}
        />
        <span className="state-label" id={`${id}-s`}>
          {locked ? t('ui.switch.required') : checked ? t('ui.switch.on') : t('ui.switch.off')}
        </span>
      </div>
    </div>
  );
}

/**
 * Whole-page loading state (P5-UX-4): a skeleton shaped like the page, not a spinner. It stays
 * invisible for the first 300 ms, so fast loads show nothing at all, and it reserves the space
 * the content will take so nothing jumps when it arrives.
 */
export function PageSkeleton({ label, rows = 3 }: { label: string; rows?: number }) {
  return (
    <div className="page-skeleton" role="status" aria-live="polite">
      <span className="visually-hidden">{label}</span>
      <div className="skeleton sk-title" aria-hidden="true" />
      <div className="skeleton sk-line" aria-hidden="true" />
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="skeleton sk-card" aria-hidden="true" />
      ))}
    </div>
  );
}

/** A short "what is happening" line for work inside a screen (no spinner). */
export function StatusLine({ label }: { label: string }) {
  return (
    <p className="status-line muted" role="status">
      {label}
    </p>
  );
}

/** Inline error for any error code, with the matching next step. */
export function ErrorNotice({
  code,
  detail,
  onRetry,
  retryLabel,
  headingLevel = 2,
  quota,
}: {
  code: string;
  detail?: string | null;
  /** The structured limit of a `quota_exceeded` problem (`quotaOf(e)`), for the reset time. */
  quota?: QuotaDetail | null;
  onRetry?: () => void;
  retryLabel?: string;
  headingLevel?: 2 | 3;
}) {
  const { t } = useT();
  const copy = errorCopy(code);
  const H = headingLevel === 2 ? 'h2' : 'h3';
  const action = copy.action;
  // One daily-limit wall on every screen: localised, never the server's English sentence.
  if (code === 'quota_exceeded') return <QuotaWall quota={quota ?? null} headingLevel={headingLevel} />;
  return (
    <div className="notice error" role="alert" data-error-code={code}>
      <H>{copy.title}</H>
      <p>{copy.body}</p>
      {detail && detail !== copy.body ? <p className="muted">{detail}</p> : null}
      {action === 'fix_mic' ? (
        <ol>
          {micFixSteps(navigator.userAgent).map((s) => (
            <li key={s}>{s}</li>
          ))}
        </ol>
      ) : null}
      <div className="row">
        {onRetry && (action === 'record_again' || action === 'retry' || action === 'fix_mic') ? (
          <button type="button" className="btn primary" onClick={onRetry}>
            {retryLabel ?? (action === 'retry' ? t('ui.error.tryAgain') : t('ui.error.recordAgain'))}
          </button>
        ) : null}
        {action === 'sign_in' ? (
          <Link className="btn" to="/login">
            {t('ui.error.logIn')}
          </Link>
        ) : null}
        {action === 'open_account' ? (
          <Link className="btn" to="/account">
            {t('ui.error.openAccount')}
          </Link>
        ) : null}
        {action === 'back_to_list' ? (
          <Link className="btn" to="/practice">
            {t('ui.error.backToPractice')}
          </Link>
        ) : null}
        {action === 'upgrade' ? (
          <Link className="btn primary" to="/pricing">
            {t('ui.error.seePlans')}
          </Link>
        ) : null}
      </div>
    </div>
  );
}
