import { Link } from 'react-router';
import { ErrorNotice } from '../components/ui';
import { useT } from '../i18n/useT';

/**
 * Error card for a streamed take. When the live service itself is unavailable, the generic
 * "retry" does not apply: offer one Try again (while `canRetry`) and always a way back to Speak.
 */
export function StreamError({ code, detail, canRetry, onRetry }: { code: string; detail: string | null; canRetry: boolean; onRetry: () => void }) {
  const { t } = useT();
  if (code !== 'realtime_unavailable') return <ErrorNotice code={code} detail={detail} onRetry={onRetry} />;
  return (
    <>
      <ErrorNotice code={code} detail={detail} />
      <div className="actions">
        {canRetry ? (
          <button type="button" className="btn primary" onClick={onRetry}>
            {t('ui.error.tryAgain')}
          </button>
        ) : null}
        <Link className={canRetry ? 'btn' : 'btn primary'} to="/speak">
          {t('speak.backToSpeak')}
        </Link>
      </div>
    </>
  );
}
