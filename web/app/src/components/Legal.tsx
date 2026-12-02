import { Link, useParams } from 'react-router';
import { useAuth } from '../auth/AuthContext';
import { useT } from '../i18n/useT';

function LegalNotFound() {
  const { t } = useT();
  return (
    <section>
      <h1>{t('notFound.title')}</h1>
      <p className="lead">
        <a href="/">{t('notFound.link')}</a>
      </p>
    </section>
  );
}

/** /legal/privacy and /legal/terms. The reviewed text is not published yet: say so, and point to the real controls. */
export function Legal() {
  const { doc } = useParams();
  const { t } = useT();
  const { me } = useAuth();
  if (doc !== 'privacy' && doc !== 'terms') return <LegalNotFound />;
  const title = doc === 'privacy' ? t('legal.privacy') : t('legal.terms');
  return (
    <section>
      <h1>{title}</h1>
      <p className="lead" role="note">
        {t('legal.draft', { version: '2026-11-01' })}
      </p>
      <p>
        {me ? (
          <>
            {t('legal.yourData.intro')} <Link to="/account/privacy">{t('legal.yourData.link')}</Link>
          </>
        ) : (
          t('legal.yourData.guest')
        )}
      </p>
    </section>
  );
}
