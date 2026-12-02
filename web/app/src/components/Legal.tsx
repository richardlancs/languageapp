import { Link, useParams } from 'react-router';
import { useAuth } from '../auth/AuthContext';
import { useT } from '../i18n/useT';
import { LEGAL_DOCS } from '../legal/docs';
import { Markdown } from '../legal/Markdown';
import styles from '../legal/legal.module.css';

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

/**
 * /legal/privacy and /legal/terms: the full draft text from docs/legal, in English.
 * The draft banner comes from the document itself. Other UI languages get a one-line notice.
 */
export function Legal() {
  const { doc } = useParams();
  const { t, locale } = useT();
  const { me } = useAuth();
  if (doc !== 'privacy' && doc !== 'terms') return <LegalNotFound />;
  const title = doc === 'privacy' ? t('legal.privacy') : t('legal.terms');
  return (
    <section>
      <h1>{title}</h1>
      {locale !== 'en' ? <p className={`muted ${styles.english}`}>{t('legal.englishOnly')}</p> : null}
      <p className="lead">
        {me ? (
          <>
            {t('legal.yourData.intro')} <Link to="/account/privacy">{t('legal.yourData.link')}</Link>
          </>
        ) : (
          t('legal.yourData.guest')
        )}
      </p>
      <div className={styles.doc} lang="en">
        <Markdown source={LEGAL_DOCS[doc]} />
      </div>
    </section>
  );
}
