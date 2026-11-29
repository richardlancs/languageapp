import { useRef, useState, type MouseEvent, type ReactNode } from 'react';
import { Link } from 'react-router';
import { prefersReducedMotion, SHARED_CTA, SharedElement, usePageNavigate } from '../components/transitions';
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
 * The "Start free" button. On click it keeps its place, shrinks from a pill into a circle with a
 * spinner (shape morph, --motion-base), then the page changes: the circle becomes the sign-up
 * form's button (shared element). It stays a real link: middle click, new tab and copy link work,
 * and with reduced motion it navigates at once. The circle sits where the pill started.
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
    // Width can't transition from auto: pin today's width, then morph to a circle. The margin
    // grows by what the width loses, so the link beside it stays where it is.
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    el.style.width = `${w}px`;
    el.style.marginInlineEnd = '0px';
    void el.offsetWidth;
    el.style.width = `${h}px`;
    el.style.marginInlineEnd = `${w - h}px`;
    setPending(true);
    // Navigate once the morph has played, unless the link has left the page meanwhile. (No
    // effect cleanup here: a click can land before the first effects run, and Strict Mode's
    // rehearsal unmount would cancel it.)
    window.setTimeout(() => {
      if (el.isConnected) go(to);
    }, tokenMs('--motion-base') * 1.2);
  }

  return (
    <SharedElement name={SHARED_CTA} active={pending}>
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
    </SharedElement>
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
