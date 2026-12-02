import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { matchPath, useLocation } from 'react-router';
import { useT } from '../i18n/useT';

/** Route pattern -> message key for the page name (document title + live announcement). */
export const ROUTE_TITLES: [string, string][] = [
  ['/welcome', 'landing.hero.title'],
  ['/signup', 'auth.signup.title'],
  ['/login', 'auth.login.title'],
  ['/onboarding/language', 'onboarding.language.title'],
  ['/onboarding/goal', 'onboarding.goal.title'],
  ['/onboarding/consent', 'onboarding.consent.title'],
  ['/onboarding/mic', 'onboarding.mic.title'],
  ['/legal/:doc', 'legal.terms'],
  ['/pricing', 'billing.pricing.title'],
  ['/practice/:itemId/result/:attemptId', 'title.results'],
  ['/practice/:itemId', 'title.drill'],
  ['/placement', 'today.placement.title'],
  ['/session/:sessionId/summary', 'title.summary'],
  ['/session/:sessionId', 'title.session'],
  ['/speak/free/:itemId', 'title.freeSpeech'],
  ['/speak/conversation/:conversationId', 'title.conversation'],
  ['/today', 'nav.today'],
  ['/courses', 'courses.title'],
  ['/courses/:courseId', 'courses.detailTitle'],
  ['/practice', 'practice.list.title'],
  ['/progress', 'progress.title'],
  ['/speak', 'speak.hub.title'],
  ['/reports', 'report.title'],
  ['/account', 'account.title'],
  ['/account/billing', 'billing.account.title'],
  ['/account/privacy', 'privacy.title'],
];

/** A page can name itself more precisely than its route does (a lesson runs on the session routes). */
let override: string | null = null;
const overrideListeners = new Set<() => void>();
function setOverride(key: string | null) {
  override = key;
  overrideListeners.forEach((fn) => fn());
}

/** Use `key` as the page name (tab title) while the calling page is mounted. */
export function usePageTitleKey(key: string | null): void {
  useEffect(() => {
    setOverride(key);
    return () => setOverride(null);
  }, [key]);
}

export function titleKeyFor(pathname: string): string {
  for (const [pattern, key] of ROUTE_TITLES) {
    const m = matchPath({ path: pattern, end: true }, pathname);
    if (m) return pattern === '/legal/:doc' && m.params.doc === 'privacy' ? 'legal.privacy' : key;
  }
  return 'notFound.title';
}

/**
 * Per-route document.title (WCAG 2.4.2), plus on client-side navigation: moves focus to the page's
 * main heading (or the main landmark) and announces the page name in a polite live region.
 */
export function RouteA11y() {
  const { t, locale } = useT();
  const { pathname } = useLocation();
  const prev = useRef<string | null>(null);
  const [announce, setAnnounce] = useState('');

  const pageKey = useSyncExternalStore(
    (fn) => {
      overrideListeners.add(fn);
      return () => overrideListeners.delete(fn);
    },
    () => override,
  );
  const title = t('title.separator', { page: t(pageKey ?? titleKeyFor(pathname)), brand: t('shell.brand') });

  useEffect(() => {
    document.title = title;
  }, [title, locale]);

  useEffect(() => {
    const first = prev.current === null;
    const changed = prev.current !== pathname;
    prev.current = pathname;
    if (first || !changed) return;
    const main = document.getElementById('main');
    const active = document.activeElement;
    // A page that already moved focus into its content (results, drill) wins.
    if (!(main && active && active !== main && main.contains(active))) {
      const target = main?.querySelector<HTMLElement>('h1') ?? main;
      if (target) {
        if (!target.hasAttribute('tabindex')) target.setAttribute('tabindex', '-1');
        target.focus({ preventScroll: false });
      }
    }
    setAnnounce('');
    const timer = setTimeout(() => setAnnounce(document.title), 50);
    return () => clearTimeout(timer);
  }, [pathname]);

  return (
    <div className="visually-hidden" role="status" aria-live="polite" data-testid="route-announcer">
      {announce}
    </div>
  );
}
