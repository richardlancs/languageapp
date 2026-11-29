import { useRef, useState, type MouseEvent, type ReactNode } from 'react';
import { Link } from 'react-router';
import { prefersReducedMotion, usePageNavigate } from '../components/transitions';
import s from './AuthLinks.module.css';

/** A plain left click (not a new tab or window), which we take over to animate. */
function isPlainClick(e: MouseEvent<HTMLAnchorElement>) {
  return !e.defaultPrevented && e.button === 0 && !e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey;
}

/** A duration token in ms ("200ms" or "0.2s"); 0 when it can't be read. */
function tokenMs(name: string): number {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const n = parseFloat(v);
  if (!Number.isFinite(n)) return 0;
  return v.endsWith('ms') ? n : n * 1000;
}

/**
 * The "Start free" button. On click it keeps its size and place: the label gives way to a
 * spinner inside the same pill (--motion-base), then the page changes. It stays a real link:
 * middle click, new tab and copy link work, and with reduced motion it navigates at once.
 */
export function StartLink({ to, children, size = 'large' }: { to: string; children: ReactNode; size?: 'large' | 'regular' }) {
  const go = usePageNavigate();
  const ref = useRef<HTMLAnchorElement>(null);
  const [pending, setPending] = useState(false);

  function onClick(e: MouseEvent<HTMLAnchorElement>) {
    if (!isPlainClick(e)) return;
    e.preventDefault();
    if (pending) return;
    const el = ref.current;
    if (!el || prefersReducedMotion()) {
      go(to);
      return;
    }
    setPending(true);
    // Navigate once the spinner is in, unless the link has left the page meanwhile. (No effect
    // cleanup here: a click can land before the first effects run, and Strict Mode's rehearsal
    // unmount would cancel it.)
    window.setTimeout(() => {
      if (el.isConnected) go(to);
    }, tokenMs('--motion-base'));
  }

  return (
    <Link
      ref={ref}
      to={to}
      onClick={onClick}
      className={`btn primary ${s.cta} ${size === 'large' ? s.large : ''}`}
      data-state={pending ? 'pending' : 'idle'}
      aria-busy={pending || undefined}
    >
      <span className={s.label}>{children}</span>
      <span className={s.spinner} aria-hidden="true" />
    </Link>
  );
}

/** "Log in": a quiet text link in the same family (hover colour step, press, focus ring). */
export function QuietLink({ to, children, variant }: { to: string; children: ReactNode; variant: 'header' | 'hero' }) {
  const go = usePageNavigate();
  return (
    <Link
      to={to}
      className={`${s.quiet} ${variant === 'header' ? s.quietHeader : s.quietHero}`}
      onClick={(e) => {
        if (!isPlainClick(e)) return;
        e.preventDefault();
        go(to);
      }}
    >
      {children}
    </Link>
  );
}
