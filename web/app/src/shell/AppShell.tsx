import { useCallback, useEffect, useState } from 'react';
import { Link, NavLink, Outlet, useLocation } from 'react-router';
import { RouteErrorBoundary } from '../components/RouteErrorBoundary';
import { Icon } from '../components/Icon';
import { Mark } from '../components/Mark';
import { useT } from '../i18n/useT';
import { LanguagePill } from '../landing/LanguagePill';
import { useOnline } from '../offline/useOnline';
import { CommandPalette, openPalette } from './CommandPalette';
import { ShortcutSheet, useGlobalShortcuts } from './shortcuts';
import { isActive, NAV } from './nav';
import s from './AppShell.module.css';

const RAIL_KEY = 'clearspeak.rail';

function useRail(): [boolean, () => void] {
  const [open, setOpen] = useState(() => {
    try {
      const v = localStorage.getItem(RAIL_KEY);
      if (v === 'open') return true;
      if (v === 'closed') return false;
    } catch {
      /* storage blocked */
    }
    return typeof window !== 'undefined' && window.matchMedia?.('(min-width: 1280px)').matches;
  });
  const toggle = () =>
    setOpen((o) => {
      try {
        localStorage.setItem(RAIL_KEY, o ? 'closed' : 'open');
      } catch {
        /* storage blocked */
      }
      return !o;
    });
  return [open, toggle];
}

function SearchButton({ compact }: { compact?: boolean }) {
  const { t } = useT();
  const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
  return (
    <button type="button" className={compact ? s.iconBtn : s.search} onClick={openPalette} aria-label={compact ? t('nav.search') : undefined} aria-keyshortcuts={mac ? 'Meta+K' : 'Control+K'}>
      <Icon name="search" />
      {compact ? null : (
        <>
          <span className={s.searchText}>{t('nav.search')}</span>
          <kbd className={s.searchKbd} aria-hidden="true">
            {mac ? '⌘K' : 'Ctrl K'}
          </kbd>
        </>
      )}
    </button>
  );
}

/**
 * The signed-in frame. Desktop (900 px and up): a rail with the four destinations, search and
 * account, collapsible to icons (remembered). Phones: a slim top bar (mark, search, account) and a
 * bottom bar with the same four destinations. `focus`: no language switch; `bare`: no chrome at all
 * (the screen has its own FocusHeader).
 */
export function AppShell({ nav, focus, bare }: { nav: boolean; focus?: boolean; bare?: boolean }) {
  const { t } = useT();
  const online = useOnline();
  const { pathname } = useLocation();
  const [railOpen, toggleRail] = useRail();
  const [sheet, setSheet] = useState(false);
  const help = useCallback(() => setSheet(true), []);
  useGlobalShortcuts({ enabled: nav, onHelp: help });
  // Nav pages and results get the wide frame (Account uses it for its section index); billing and privacy stay at reading width.
  const wide = (nav && !pathname.startsWith('/account/')) || /\/result\//.test(pathname);

  useEffect(() => {
    document.documentElement.dataset.shell = nav ? 'app' : bare ? 'bare' : 'plain';
    return () => {
      delete document.documentElement.dataset.shell;
    };
  }, [nav, bare]);

  const offline = !online ? (
    <p className="offline-banner" role="status">
      {t('offline.banner')} <a href="/offline">{t('offline.link')}</a>
    </p>
  ) : null;
  const main = (
    <main id="main" className={`shell-main${focus ? ' focus-mode' : ''}${wide ? ' wide' : ''}`} tabIndex={-1}>
      <RouteErrorBoundary resetKey={pathname}>
        {/* No Suspense here: a fresh boundary holds its fallback for React's 300 ms throttle even when the
            page's code is already cached (measured: drill open 92 ms without, ~800 ms with). The app-level
            Suspense covers a real first load, and signed-in sessions prefetch the core-loop pages. */}
          <Outlet />
      </RouteErrorBoundary>
    </main>
  );
  const skip = (
    <a className="skip-link" href="#main">
      {t('shell.skip')}
    </a>
  );

  if (!nav) {
    return (
      <div className={`shell no-nav ${s.plain}`}>
        {skip}
        {bare ? null : (
          <header className={s.plainBar}>
            <Link className="brand" to="/">
              <Mark size={20} />
              {t('shell.brand')}
            </Link>
            {focus ? null : <LanguagePill />}
          </header>
        )}
        {offline}
        {main}
      </div>
    );
  }

  const accountHere = pathname === '/account' || pathname.startsWith('/account/');
  return (
    <div className={`shell ${s.app}`} data-rail={railOpen ? 'open' : 'closed'}>
      {skip}
      {/* Phones: slim top bar */}
      <header className={s.top}>
        <Link className="brand" to="/today">
          <Mark size={20} />
          {t('shell.brand')}
        </Link>
        <div className={s.topEnd}>
          <LanguagePill />
          <SearchButton compact />
          <NavLink to="/account" className={s.iconBtn} aria-label={t('nav.account')}>
            <Icon name="user" />
          </NavLink>
        </div>
      </header>

      {/* Desktop rail */}
      <aside className={s.rail} aria-label={t('nav.sidebar')}>
        <div className={s.railHead}>
          <Link className={s.railBrand} to="/today" aria-label={railOpen ? undefined : t('shell.brand')}>
            <Mark size={22} />
            <span className={s.railLabel}>{t('shell.brand')}</span>
          </Link>
          <button type="button" className={s.railToggle} onClick={toggleRail} aria-expanded={railOpen} aria-label={railOpen ? t('nav.collapse') : t('nav.expand')} title={railOpen ? t('nav.collapse') : t('nav.expand')}>
            <Icon name="sidebar" />
          </button>
        </div>
        <SearchButton compact={!railOpen} />
        <nav className={s.railNav} aria-label={t('nav.label')}>
          {NAV.map((n) => (
            <Link key={n.to} to={n.to} className={s.railItem} aria-current={isActive(n, pathname) ? 'page' : undefined} data-tip={railOpen ? undefined : t(n.label)}>
              <Icon name={n.icon} />
              <span className={s.railLabel}>{t(n.label)}</span>
              <kbd className={`${s.railKbd} kbd-hint`} aria-hidden="true">
                G {n.key.toUpperCase()}
              </kbd>
            </Link>
          ))}
        </nav>
        <div className={s.railFoot}>
          {railOpen ? <LanguagePill /> : null}
          <button type="button" className={s.railItem} onClick={() => setSheet(true)} data-tip={railOpen ? undefined : t('shortcuts.title')}>
            <Icon name="keyboard" />
            <span className={s.railLabel}>{t('shortcuts.title')}</span>
            <kbd className={`${s.railKbd} kbd-hint`} aria-hidden="true">
              ?
            </kbd>
          </button>
          <Link to="/account" className={s.railItem} aria-current={accountHere ? 'page' : undefined} data-tip={railOpen ? undefined : t('nav.account')}>
            <Icon name="user" />
            <span className={s.railLabel}>{t('nav.account')}</span>
          </Link>
        </div>
      </aside>

      <div className={s.body}>
        {offline}
        {main}
      </div>

      {/* Phones: bottom bar */}
      <nav className={s.bottom} aria-label={t('nav.label')}>
        {NAV.map((n) => (
          <Link key={n.to} to={n.to} aria-current={isActive(n, pathname) ? 'page' : undefined}>
            <Icon name={n.icon} />
            <span>{t(n.label)}</span>
          </Link>
        ))}
      </nav>

      <CommandPalette />
      <ShortcutSheet open={sheet} onClose={() => setSheet(false)} />
    </div>
  );
}
