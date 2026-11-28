import { useParams } from 'react-router';
import { useT } from '../i18n/useT';

export function Legal() {
  const { doc } = useParams();
  const { t } = useT();
  const title = doc === 'privacy' ? t('legal.privacy') : t('legal.terms');
  return (
    <section>
      <h1>{title}</h1>
      <p className="lead">{t('legal.draft', { version: '2026-11-01' })}</p>
    </section>
  );
}
