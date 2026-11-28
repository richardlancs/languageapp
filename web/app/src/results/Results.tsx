import { useEffect, useState } from 'react';
import { useNavigate, useParams } from 'react-router';
import { api, call, toApiError } from '../api/client';
import type { Item } from '../api/types';
import { attemptStore, type StoredAttempt } from '../attempts/store';
import { getAttempt } from '../attempts/submit';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, Spinner } from '../components/ui';
import { CoachText } from './CoachText';
import { ProsodyPanel } from './ProsodyPanel';
import { ResultsView } from './ResultsView';
import { t } from '../i18n/i18n';

export function Results() {
  const { itemId = '', attemptId = '' } = useParams();
  const nav = useNavigate();
  const { me } = useAuth();
  const [data, setData] = useState<StoredAttempt | null>(() => attemptStore.get(attemptId) ?? null);
  const [item, setItem] = useState<Item | null>(null);
  const [error, setError] = useState<{ code: string; detail: string | null } | null>(null);

  useEffect(() => {
    if (data) return;
    getAttempt(attemptId)
      .then((a) => {
        if (a.status === 'scored' && a.result) setData({ itemId: a.item_id, outcome: { result: a.result, feedback: a.feedback }, recording: null });
        else if (a.status === 'failed') setError({ code: a.failure?.code ?? 'internal', detail: a.failure?.detail ?? null });
        else setError({ code: 'scoring_timeout', detail: null });
      })
      .catch((e) => setError({ code: toApiError(e).code, detail: null }));
  }, [attemptId, data]);

  useEffect(() => {
    call(api.GET('/v1/items/{item_id}', { params: { path: { item_id: itemId } } }))
      .then(setItem)
      .catch(() => setItem(null));
  }, [itemId]);

  async function next() {
    try {
      const page = await call(api.GET('/v1/items', { params: { query: { limit: 100 } } }));
      const i = page.items.findIndex((it) => it.id === itemId);
      const nextItem = i >= 0 ? page.items[i + 1] : undefined;
      nav(nextItem ? `/practice/${nextItem.id}` : '/practice');
    } catch {
      nav('/practice');
    }
  }

  if (error) return <ErrorNotice code={error.code} detail={error.detail} onRetry={() => nav(`/practice/${itemId}`)} />;
  if (!data) return <Spinner label={t('results.loading')} />;
  return (
    <ResultsView
      result={data.outcome.result}
      feedback={data.outcome.feedback}
      recording={data.recording}
      item={item}
      accent={me?.target_accent ?? 'us'}
      onTryAgain={() => nav(`/practice/${itemId}`)}
      onNext={next}
      coach={<CoachText attemptId={attemptId} />}
      prosody={<ProsodyPanel attemptId={attemptId} result={data.outcome.result} />}
    />
  );
}
