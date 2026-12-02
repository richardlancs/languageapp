import { useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { api, call, toApiError } from '../api/client';
import type { Item, Scenario } from '../api/types';
import { quotaOf, type QuotaDetail } from '../billing/QuotaWall';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { useT } from '../i18n/useT';
import type { FreeSpeechTask } from '../api/types';
import { promptInfo } from './freeSpeech';
import { scenarioText } from './scenarioText';

/** Prompt categories in the order the hub lists them (`speak.category.*`). */
const CATEGORIES: FreeSpeechTask[] = ['open_question', 'picture_description', 'interview_answer'];
/** Prompts shown per category before "Show more". */
export const PROMPTS_PER_CATEGORY = 4;

function PromptGroup({ task, prompts }: { task: FreeSpeechTask; prompts: Item[] }) {
  const { t } = useT();
  const [all, setAll] = useState(false);
  const shown = all ? prompts : prompts.slice(0, PROMPTS_PER_CATEGORY);
  const hidden = prompts.length - PROMPTS_PER_CATEGORY;
  return (
    <section aria-labelledby={`cat-${task}`}>
      <h3 id={`cat-${task}`}>{t(`speak.category.${task}`)}</h3>
      <ul className="stack" style={{ listStyle: 'none', padding: 0, margin: 0 }}>
        {shown.map((p) => (
          <li key={p.id}>
            <Link className="card" style={{ display: 'block', textDecoration: 'none', color: 'inherit' }} to={`/speak/free/${p.id}`}>
              <strong style={{ display: 'block' }} lang="en">
                {p.text}
              </strong>
            </Link>
          </li>
        ))}
      </ul>
      {hidden > 0 ? (
        <button type="button" className="btn" aria-expanded={all} onClick={() => setAll((v) => !v)}>
          {all ? t('speak.hub.showLess') : t('speak.hub.showMore', { n: hidden })}
        </button>
      ) : null}
    </section>
  );
}

/** /speak: free-speech prompts and conversation scenarios. */
export function SpeakHub() {
  const { t } = useT();
  const nav = useNavigate();
  const [prompts, setPrompts] = useState<Item[] | null>(null);
  const [scenarios, setScenarios] = useState<Scenario[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [quota, setQuota] = useState<QuotaDetail | null>(null);
  const [starting, setStarting] = useState<string | null>(null);

  useEffect(() => {
    let off = false;
    call(api.GET('/v1/items', { params: { query: { type: 'prompt', limit: 100 } } }))
      .then((p) => !off && setPrompts(p.items))
      .catch((e) => !off && (setPrompts([]), setError(toApiError(e).code)));
    call(api.GET('/v1/scenarios'))
      .then((s) => !off && setScenarios(s.scenarios))
      .catch((e) => !off && (setScenarios([]), setError(toApiError(e).code)));
    return () => {
      off = true;
    };
  }, []);

  async function startConversation(s: Scenario) {
    setStarting(s.id);
    setError(null);
    setQuota(null);
    try {
      const c = await call(api.POST('/v1/conversations', { body: { scenario_id: s.id }, headers: { 'Idempotency-Key': crypto.randomUUID() } }));
      nav(`/speak/conversation/${c.id}`);
    } catch (e) {
      setError(toApiError(e).code);
      setQuota(quotaOf(e));
      setStarting(null);
    }
  }

  return (
    <section aria-labelledby="speak-h">
      <h1 id="speak-h">{t('speak.hub.title')}</h1>
      <p className="lead">{t('speak.hub.lead')}</p>
      {error ? <ErrorNotice code={error} quota={quota} /> : null}

      <h2>{t('speak.hub.convTitle')}</h2>
      <p className="muted">{t('speak.hub.convLead')}</p>
      {scenarios === null ? (
        <PageSkeleton label={t('shell.loading')} />
      ) : (
        <ul className="stack" style={{ listStyle: 'none', padding: 0, margin: 0 }} aria-label={t('speak.hub.scenarios')}>
          {scenarios.map((s, i) => (
            <li key={s.id} className="card">
              <h3 style={{ margin: 0 }}>{scenarioText(s, 'title')}</h3>
              <p style={{ margin: '4px 0' }}>{scenarioText(s, 'description')}</p>
              <p className="muted" style={{ margin: '4px 0' }}>
                {t('speak.hub.roles', { you: scenarioText(s, 'learner_role'), partner: scenarioText(s, 'partner_role'), level: s.level, turns: s.max_learner_turns })}
              </p>
              <button
                type="button"
                // One primary action per screen (P5-UX-9): the first scenario is the suggested one.
                className={i === 0 ? 'btn primary' : 'btn'}
                disabled={starting !== null} onClick={() => void startConversation(s)} aria-label={t('speak.hub.startAria', { title: scenarioText(s, 'title') })}>
                {starting === s.id ? t('speak.hub.starting') : t('speak.hub.start')}
              </button>
            </li>
          ))}
        </ul>
      )}

      <h2>{t('speak.hub.freeTitle')}</h2>
      {prompts === null ? (
        <PageSkeleton label={t('shell.loading')} />
      ) : prompts.length === 0 ? (
        <p className="muted">{t('speak.hub.noPrompts')}</p>
      ) : (
        CATEGORIES.map((task) => {
          const group = prompts.filter((p) => promptInfo(p).task === task);
          return group.length ? <PromptGroup key={task} task={task} prompts={group} /> : null;
        })
      )}
    </section>
  );
}
