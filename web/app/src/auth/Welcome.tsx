import { Link } from 'react-router';
import { useT } from '../i18n/useT';

export function Welcome() {
  const { t } = useT();
  return (
    <section aria-labelledby="welcome-h">
      <h1 id="welcome-h">{t('auth.welcome.title')}</h1>
      <p className="lead">{t('auth.welcome.lead')}</p>
      <div className="actions">
        <Link className="btn primary" to="/signup">
          {t('auth.welcome.start')}
        </Link>
        <Link className="btn" to="/login">
          {t('auth.welcome.haveAccount')}
        </Link>
        <Link className="btn" to="/offline">
          {t('offline.link')}
        </Link>
      </div>
    </section>
  );
}
