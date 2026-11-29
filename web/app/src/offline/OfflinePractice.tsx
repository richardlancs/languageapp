import { useCallback, useEffect, useState } from 'react';
import { Link, useParams } from 'react-router';
import type { Accent, Item } from '../api/types';
import { useAuth } from '../auth/AuthContext';
import { PageSkeleton } from '../components/ui';
import { useT } from '../i18n/useT';
import { Prompt } from '../practice/Drill';
import { KIND_LABEL } from '../practice/kinds';
import { uploadTypeFor } from '../recorder/mime';
import { RecordButton } from '../recorder/RecordButton';
import { useRecorder } from '../recorder/useRecorder';
import { Waveform } from '../recorder/Waveform';
import { getPack, itemWithLocalAudio, refreshPack } from './packCache';
import { enqueueAttempt } from './queue';
import type { DrillPack, QueuedAttempt } from './types';
import { useOnline } from './useOnline';
import { useQueue } from './useQueue';

function usePack() {
  const [pack, setPack] = useState<DrillPack | null | undefined>(undefined);
  useEffect(() => {
    let off = false;
    getPack()
      .then((p) => !off && setPack(p ?? null))
      .catch(() => !off && setPack(null));
    return () => {
      off = true;
    };
  }, []);
  return [pack, setPack] as const;
}

export function QueueList({ items }: { items: QueuedAttempt[] }) {
  const { t } = useT();
  if (!items.length) return <p className="muted">{t('offline.queue.empty')}</p>;
  return (
    <ul className="stack" style={{ listStyle: 'none', padding: 0, margin: 0 }} data-testid="offline-queue">
      {[...items].reverse().map((a) => (
        <li key={a.client_attempt_id} className="card" data-status={a.status}>
          <strong lang="en">{a.item_text}</strong>
          <p className="muted" style={{ margin: '4px 0 0' }} role="status">
            {a.status === 'scored' && a.result ? t('offline.state.scored', { score: Math.round(a.result.overall_0_100) }) : t(`offline.state.${a.status}`)}
          </p>
        </li>
      ))}
    </ul>
  );
}

export function OfflineHome() {
  const { t } = useT();
  const { me } = useAuth();
  const online = useOnline();
  const { items } = useQueue();
  const [pack, setPack] = usePack();
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const download = async () => {
    if (!me?.l1) return;
    setBusy(true);
    setNote(null);
    try {
      const r = await refreshPack({ l1: me.l1, accent: me.target_accent ?? 'us' });
      setPack(r.pack);
      setNote(t('offline.pack.updated'));
    } catch {
      setNote(t('offline.pack.failed'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section aria-labelledby="offline-h">
      <h1 id="offline-h">{t('offline.title')}</h1>
      <p className="lead">{t('offline.lead')}</p>
      <p role="status" data-testid="net-status" className="muted">
        {online ? t('offline.status.online') : t('offline.status.offline')}
      </p>
      {pack === undefined ? <PageSkeleton label={t('shell.loading')} /> : null}
      {pack === null ? <p className="muted">{t('offline.pack.none')}</p> : null}
      {pack ? (
        <>
          <p className="muted">{t('offline.pack.info', { count: pack.items.length, version: String(pack.version) })}</p>
          <ul className="stack" style={{ listStyle: 'none', padding: 0, margin: 0 }}>
            {pack.items.map((it) => (
              <li key={it.id}>
                <Link className="card" style={{ display: 'block' }} to={`/offline/${it.id}`}>
                  <span lang="en">{it.text}</span> <span className="muted">· {KIND_LABEL[it.type]}</span>
                </Link>
              </li>
            ))}
          </ul>
        </>
      ) : null}
      <div className="actions">
        {me?.l1 ? (
          <button type="button" className="btn" onClick={() => void download()} disabled={busy || !online}>
            {busy ? t('offline.pack.downloading') : t('offline.pack.download')}
          </button>
        ) : null}
      </div>
      {note ? <p role="status">{note}</p> : null}
      <h2>{t('offline.queue.title')}</h2>
      <QueueList items={items} />
    </section>
  );
}

export function OfflineDrill() {
  const { t } = useT();
  const { itemId = '' } = useParams();
  const { me } = useAuth();
  const [pack] = usePack();
  const [local, setLocal] = useState<{ item: Item; accent: Accent } | null>(null);
  const [savedId, setSavedId] = useState<string | null>(null);
  const { items } = useQueue();
  const { recorder, state } = useRecorder();
  const [error, setError] = useState(false);

  const packItem = pack?.items.find((i) => i.id === itemId);
  useEffect(() => {
    if (!pack || !packItem) return;
    const it = packItem;
    let revoke = () => undefined as void;
    let off = false;
    void itemWithLocalAudio(it).then((r) => {
      if (off) return r.revoke();
      revoke = r.revoke;
      setLocal({ item: r.item, accent: me?.target_accent ?? pack.audio[0]?.accent ?? 'us' });
    });
    return () => {
      off = true;
      revoke();
    };
  }, [pack, packItem, me?.target_accent]);

  const onRecorded = useCallback(
    async (blob: Blob, mimeType: string, item: Item) => {
      const type = uploadTypeFor(mimeType);
      if (!type) return setError(true);
      try {
        const q = await enqueueAttempt({ itemId: item.id, itemText: item.text, audio: new Blob([blob], { type }) });
        setSavedId(q.client_attempt_id);
      } catch {
        setError(true);
      }
    },
    [],
  );
  const item = local?.item;
  useEffect(
    () =>
      recorder.subscribe((s) => {
        if (s.kind !== 'recorded' || !item) return;
        const { blob, mimeType } = s.recording;
        queueMicrotask(() => {
          recorder.reset();
          void onRecorded(blob, mimeType, item);
        });
      }),
    [recorder, item, onRecorded],
  );

  if (pack !== undefined && !packItem) return <p className="muted">{t('offline.pack.none')}</p>;
  if (!local) return <PageSkeleton label={t('shell.loading')} />;
  const saved = items.find((a) => a.client_attempt_id === savedId);
  const recording = state.kind === 'recording';
  return (
    <section aria-labelledby="off-prompt">
      <div className="row spread">
        <Link className="btn small" to="/offline">
          {t('offline.back')}
        </Link>
      </div>
      <Prompt item={local.item} accent={local.accent} onAccent={(a) => setLocal({ ...local, accent: a })} headingId="off-prompt" />
      <RecordButton state={state} busy={false} onStart={() => void recorder.start()} onStop={() => recorder.stop('user')} />
      <Waveform analyser={recorder.analyser} active={recording} />
      <p className="muted center">{t('offline.drill.hint')}</p>
      <div aria-live="polite">
        {saved ? (
          <div className="card" data-testid="first-pass">
            <p style={{ margin: 0 }}>
              {saved.status === 'scored' && saved.result ? t('offline.state.scored', { score: Math.round(saved.result.overall_0_100) }) : t('offline.saved')}
            </p>
          </div>
        ) : null}
        {error ? <p role="alert">{t('offline.error')}</p> : null}
      </div>
    </section>
  );
}
