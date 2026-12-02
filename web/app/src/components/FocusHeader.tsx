import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { useT } from '../i18n/useT';
import { Icon } from './Icon';
import styles from './FocusHeader.module.css';

export interface FocusHeaderProps {
  /** Leaves the screen (navigates, or ends the session). Called once the learner has confirmed. */
  onLeave: () => void;
  /**
   * Ask before leaving, saying what would be lost. Leave it out (or null) when nothing would be
   * lost: the close button and Escape then leave straight away.
   */
  confirm?: string | null;
  /** Disables the close button (the leave is already under way). */
  busy?: boolean;
  /** Progress, title or kind label shown beside the close button. */
  children?: ReactNode;
  className?: string;
}

/**
 * The one way out of a focus screen (drill, lesson and session, free speech, conversation,
 * placement): a close button (X, accessible name "Leave") at the start of the screen's own
 * header. Escape does the same. The global app bar is hidden on these screens, so this is the
 * only exit. Confirms only when `confirm` says progress would be lost.
 */
export function FocusHeader({ onLeave, confirm, busy = false, children, className }: FocusHeaderProps) {
  const { t } = useT();
  const [asking, setAsking] = useState(false);
  const titleId = useId();
  const keepRef = useRef<HTMLButtonElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const latest = useRef({ confirm, busy, asking, onLeave });
  useEffect(() => {
    latest.current = { confirm, busy, asking, onLeave };
  });

  const request = useCallback(() => {
    const c = latest.current;
    if (c.busy) return;
    if (c.confirm) setAsking(true);
    else c.onLeave();
  }, []);

  const keepGoing = useCallback(() => {
    setAsking(false);
    closeRef.current?.focus();
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      // Another dialog or menu that is open owns Escape.
      const el = e.target as HTMLElement | null;
      if (el?.closest('[aria-modal="true"], [role="dialog"], [role="menu"], [role="listbox"]')) return;
      if (latest.current.asking) keepGoing();
      else request();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [request, keepGoing]);

  useEffect(() => {
    if (asking) keepRef.current?.focus();
  }, [asking]);

  return (
    <>
      <div className={`session-head ${styles.head}${className ? ` ${className}` : ''}`}>
        <button ref={closeRef} type="button" className={`btn small ${styles.leave}`} aria-label={t('focus.leave')} disabled={busy} onClick={request}>
          <Icon name="close" />
        </button>
        <div className={styles.body}>{children}</div>
      </div>
      {asking && confirm ? (
        <div className={styles.confirm} role="alertdialog" aria-labelledby={titleId}>
          <h2 id={titleId}>{t('focus.confirm.title')}</h2>
          <p>{confirm}</p>
          <div className={styles.choices}>
            <button ref={keepRef} type="button" className="btn primary" onClick={keepGoing}>
              {t('focus.confirm.keep')}
            </button>
            <button type="button" className="btn" onClick={() => latest.current.onLeave()}>
              {t('focus.confirm.leave')}
            </button>
          </div>
        </div>
      ) : null}
    </>
  );
}
