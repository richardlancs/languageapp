import { Link } from 'react-router';
import { SHARED_HEADER, SharedElement } from '../components/transitions';
import { Mark } from '../components/Mark';
import { useT } from '../i18n/useT';
import { QuietLink } from './AuthLinks';
import { LanguagePill } from './LanguagePill';
import s from './SiteHeader.module.css';

/**
 * The guest header, the same on the landing page, sign up and log in: brand, language pill and
 * one quiet link. It floats over the page (no band, no rule) and is one shared element in the
 * page transition, so it stays put while only the main area cross-fades.
 */
export function SiteHeader({ link, tone = 'page' }: { link: 'login' | 'signup'; tone?: 'page' | 'stage' }) {
  const { t } = useT();
  return (
    <SharedElement name={SHARED_HEADER}>
      <header className={`${s.header} ${tone === 'stage' ? 'theme-stage' : ''}`} data-tone={tone}>
        <div className={s.inner}>
          <Link className={s.brand} to="/welcome">
            <Mark size={20} />
            {t('shell.brand')}
          </Link>
          <div className={s.end}>
            <LanguagePill />
            {link === 'login' ? (
              <QuietLink to="/login" variant="header">
                {t('landing.header.login')}
              </QuietLink>
            ) : (
              <QuietLink to="/signup" variant="header">
                {t('landing.hero.cta')}
              </QuietLink>
            )}
          </div>
        </div>
      </header>
    </SharedElement>
  );
}
