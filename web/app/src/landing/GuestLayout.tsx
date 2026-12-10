import { Outlet } from 'react-router';
import { PageTransition } from '../components/transitions';
import { useT } from '../i18n/useT';
import { Mark } from '../components/Mark';
import { SiteHeader } from './SiteHeader';
import s from './GuestLayout.module.css';

/**
 * Sign up and log in: the landing page's header over the same dark stage, with the mark standing
 * faintly behind a card. The stage is a fixed backdrop outside the page transition, the header is
 * a shared element, and only the main area fades in (a transition boundary must have no DOM node above
 * it, so the three are siblings).
 */
export function GuestLayout({ link }: { link: 'login' | 'signup' }) {
  const { t } = useT();
  return (
    <>
      <div className={`theme-stage ${s.backdrop}`} aria-hidden="true">
        <Mark size={560} className={s.ghost} />
      </div>
      <a className="skip-link" href="#main">
        {t('shell.skip')}
      </a>
      <SiteHeader link={link} tone="stage" />
      <PageTransition>
        <main id="main" tabIndex={-1} className={s.main}>
          <div className={s.card}>
            <Outlet />
          </div>
        </main>
      </PageTransition>
    </>
  );
}
