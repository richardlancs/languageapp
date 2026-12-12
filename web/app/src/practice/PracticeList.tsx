import { useCallback, useEffect, useState } from 'react';
import { SectionTabs, LEARN_TABS } from '../components/SectionTabs';
import { Link, useSearchParams } from 'react-router';
import { api, call, toApiError } from '../api/client';
import type { Item, ItemKind } from '../api/types';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { skillName } from '../i18n/skillName';
import { KIND_LABEL, PRACTICE_KINDS } from './kinds';
import { useT } from '../i18n/useT';
import { prefetchItem } from './prefetch';

export function PracticeList() {
  const { t } = useT();
  const [params, setParams] = useSearchParams();
  const kind = (params.get('type') as ItemKind | null) ?? null;
  const [reload, setReload] = useState(0);
  const key = `${kind ?? ''}|${reload}`;
  const [page, setPage] = useState<{ key: string; items: Item[]; cursor: string | null } | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [failure, setFailure] = useState<{ key: string; code: string } | null>(null);
  const items = page?.key === key ? page.items : null;
  const cursor = page?.key === key ? page.cursor : null;
  const error = failure?.key === key ? failure : null;

  const load = useCallback(
    async (after: string | null) => {
      const page = await call(
        api.GET('/v1/items', { params: { query: { ...(kind ? { type: kind } : {}), ...(after ? { cursor: after } : {}), limit: 20 } } }),
      );
      return page;
    },
    [kind],
  );

  useEffect(() => {
    let cancelled = false;
    load(null)
      .then((p) => !cancelled && setPage({ key, items: p.items, cursor: p.next_cursor }))
      .catch((e) => !cancelled && setFailure({ key, code: toApiError(e).code }));
    return () => {
      cancelled = true;
    };
  }, [load, key]);

  async function more() {
    if (!cursor) return;
    setLoadingMore(true);
    try {
      const p = await load(cursor);
      setPage((prev) => ({ key, items: [...(prev?.items ?? []), ...p.items], cursor: p.next_cursor }));
    } catch (e) {
      setFailure({ key, code: toApiError(e).code });
    } finally {
      setLoadingMore(false);
    }
  }

  return (
    <section aria-labelledby="pl-h">
      <SectionTabs label="learn.tabs.label" tabs={LEARN_TABS} />
      <h1 id="pl-h">{t('practice.list.title')}</h1>
      <p className="lead">{t('practice.list.lead')}</p>
      <div className="row" role="group" aria-label={t('practice.list.filter')} style={{ marginBottom: 16 }}>
        <button type="button" className="btn small" aria-pressed={kind === null} onClick={() => setParams({})}>
          {t('practice.list.all')}
        </button>
        {PRACTICE_KINDS.map((k) => (
          <button key={k.value} type="button" className="btn small" aria-pressed={kind === k.value} onClick={() => setParams({ type: k.value })}>
            {k.label}
          </button>
        ))}
      </div>
      {error ? <ErrorNotice code={error.code} onRetry={() => setReload((n) => n + 1)} /> : null}
      {!items && !error ? <PageSkeleton label={t('practice.list.loading')} /> : null}
      {items && items.length === 0 ? <p className="muted">{t('practice.list.empty')}</p> : null}
      {items && items.length > 0 ? (
        <ul className="stack" style={{ listStyle: 'none', padding: 0, margin: 0 }} aria-label={t('practice.list.items')}>
          {items.map((it) => (
            <li key={it.id}>
              <Link
                to={`/practice/${it.id}`}
                className="card row spread lesson-card"
                style={{ textDecoration: 'none', color: 'inherit', margin: 0 }}
                // Start loading on touch, not on release (P5-UX-4).
                onPointerDown={() => void prefetchItem(it.id)}
                onMouseEnter={() => void prefetchItem(it.id)}
                onFocus={() => void prefetchItem(it.id)}
              >
                <span>
                  <strong lang="en" style={{ fontSize: 'var(--font-size-lg)' }}>
                    {it.text}
                  </strong>
                  <br />
                  <span className="muted">
                    {KIND_LABEL[it.type]} · {it.level}
                    {it.primary_skill ? ` · ${t('practice.focus', { skill: skillName(it.primary_skill) })}` : ''}
                  </span>
                </span>
                <span aria-hidden="true">›</span>
              </Link>
            </li>
          ))}
        </ul>
      ) : null}
      {cursor ? (
        <div className="actions">
          <button type="button" className="btn" onClick={more} disabled={loadingMore}>
            {loadingMore ? t('shell.loading') : t('practice.list.more')}
          </button>
        </div>
      ) : null}
    </section>
  );
}
