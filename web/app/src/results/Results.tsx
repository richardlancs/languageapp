import { useEffect, useMemo, useState } from 'react';
import { useNavigate, useParams } from 'react-router';
import { toApiError } from '../api/client';
import type { Item } from '../api/types';
import { attemptStore, type StoredAttempt } from '../attempts/store';
import { getAttempt } from '../attempts/submit';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { CoachText } from './CoachText';
import { ProsodyPanel } from './ProsodyPanel';
import { ResultsView } from './ResultsView';
import { t } from '../i18n/i18n';
import { loadItem, nextItemId, prefetchItem } from '../practice/prefetch';
import { rememberTake } from './previousTake';

export function Results() {
  const { itemId = '', attemptId = '' } = useParams();
  const nav = useNavigate();
  const { me } = useAuth();
  const [data, setData] = useState<StoredAttempt | null>(() => attemptStore.get(attemptId) ?? null);
  const [item, setItem] = useState<Item | null>(null);
  // The take before this one on the same item (score roll, changed sounds). Read once per attempt.
  // rememberTake is idempotent per attempt, so computing it during render is safe.
  const result = data?.outcome.result ?? null;
  const previous = useMemo(() => (result ? rememberTake(itemId, attemptId, result) : null), [itemId, attemptId, result]);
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
    loadItem(itemId)
      .then(setItem)
      .catch(() => setItem(null));
  }, [itemId]);

  // Preload the next drill (item and reference audio) while the learner reads the result.
  useEffect(() => {
    let cancelled = false;
    nextItemId(itemId)
      .then((id) => {
        if (id && !cancelled) void prefetchItem(id);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [itemId]);

  async function next() {
    try {
      const id = await nextItemId(itemId);
      nav(id ? `/practice/${id}` : '/practice');
    } catch {
      nav('/practice');
    }
  }

  if (error) return <ErrorNotice code={error.code} detail={error.detail} onRetry={() => nav(`/practice/${itemId}`)} />;
  if (!data) return <PageSkeleton label={t('results.loading')} />;
  return (
    <ResultsView
      result={data.outcome.result}
      feedback={data.outcome.feedback}
      recording={data.recording}
      item={item}
      accent={me?.target_accent ?? 'us'}
      onTryAgain={() => nav(`/practice/${itemId}`, { replace: true })}
      nextLabel={t('results.nextSentence')}
      onNext={next}
      coach={<CoachText attemptId={attemptId} />}
      prosody={<ProsodyPanel attemptId={attemptId} result={data.outcome.result} />}
      previous={previous}
    />
  );
}
