import { Outlet } from 'react-router';
import { PageTransition } from '../components/transitions';
import { useT } from '../i18n/useT';
import desk1200 from './hero/desk-wall-1200.webp';
import { SiteHeader } from './SiteHeader';
import s from './GuestLayout.module.css';

/**
 * Sign up and log in: the landing page's header over the same room, now far out of focus behind
 * a card. The room is a fixed backdrop outside the page transition, the header is a shared
 * element, and only the main area fades in (a transition boundary must have no DOM node above
 * it, so the three are siblings).
 */
export function GuestLayout({ link }: { link: 'login' | 'signup' }) {
  const { t } = useT();
  return (
    <>
      <div className={s.backdrop} aria-hidden="true">
        <img className={s.room} src={desk1200} width={1200} height={825} alt="" />
      </div>
      <a className="skip-link" href="#main">
        {t('shell.skip')}
      </a>
      <SiteHeader link={link} />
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
