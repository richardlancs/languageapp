import { Link, useLocation } from 'react-router';
import { useT } from '../i18n/useT';
import s from './SectionTabs.module.css';

/**
 * Secondary navigation inside a destination (Learn: Courses · Drills; Progress: Sounds · Weekly
 * reports). These are links between pages, so it is a nav with aria-current, not an ARIA tablist.
 */
export function SectionTabs({ label, tabs }: { label: string; tabs: { to: string; label: string }[] }) {
  const { t } = useT();
  const { pathname } = useLocation();
  return (
    <nav className={s.tabs} aria-label={t(label)}>
      {tabs.map((tab) => {
        const here = pathname === tab.to || pathname.startsWith(`${tab.to}/`);
        return (
          <Link key={tab.to} to={tab.to} className={s.tab} aria-current={here ? 'page' : undefined}>
            {t(tab.label)}
          </Link>
        );
      })}
    </nav>
  );
}

export const LEARN_TABS = [
  { to: '/courses', label: 'nav.courses' },
  { to: '/practice', label: 'nav.practice' },
];
export const PROGRESS_TABS = [
  { to: '/progress', label: 'progress.tabs.sounds' },
  { to: '/reports', label: 'progress.tabs.reports' },
];
