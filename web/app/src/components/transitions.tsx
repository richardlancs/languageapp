import { addTransitionType, startTransition, useCallback, ViewTransition, type ReactNode } from 'react';
import { useNavigate } from 'react-router';
import './transitions.css';

/**
 * Page transitions from the landing page to sign up and log in (View Transitions API, through
 * React's <ViewTransition>). Only navigations started with `usePageNavigate` carry the
 * `cs-page` transition type, so every other route change, the back button included, stays an
 * instant swap. Where the browser has no View Transitions, or the person asks for reduced motion,
 * the navigation is instant too.
 */
export const PAGE_TRANSITION = 'cs-page';

/** Shared-element names: the brand, and the call to action that becomes the form's button. */
export const SHARED_BRAND = 'cs-brand';
export const SHARED_CTA = 'cs-cta';

/** A class for our page transition only; `none` for every other transition. */
const only = (cls: string) => ({ [PAGE_TRANSITION]: cls, default: 'none' });

export function prefersReducedMotion(): boolean {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** True when the page transition will run: the browser supports it and motion is welcome. */
export function pageTransitionsOn(): boolean {
  return typeof document !== 'undefined' && 'startViewTransition' in document && !prefersReducedMotion();
}

/** navigate(to) with the page transition when it can run, an instant navigation otherwise. */
export function usePageNavigate() {
  const navigate = useNavigate();
  return useCallback(
    (to: string) => {
      if (!pageTransitionsOn()) {
        void navigate(to);
        return;
      }
      startTransition(() => {
        addTransitionType(PAGE_TRANSITION);
        void navigate(to);
      });
    },
    [navigate],
  );
}

/** A whole page: it fades out as it leaves, and fades in with a small upward settle as it arrives. */
export function PageTransition({ children }: { children: ReactNode }) {
  return (
    <ViewTransition enter={only('cs-page-in')} exit={only('cs-page-out')} update="none" default="none">
      {children}
    </ViewTransition>
  );
}

/**
 * One element that appears on both pages (the brand, the call to action and the form's button):
 * it moves and resizes from the old page to the new one. `active` is false on copies that should
 * not take part (two links with the same name on one page would cancel the pair).
 */
export function SharedElement({ name, active = true, children }: { name: string; active?: boolean; children: ReactNode }) {
  return (
    <ViewTransition name={active ? name : undefined} share={only('cs-morph')} enter="none" exit="none" update="none" default="none">
      {children}
    </ViewTransition>
  );
}
