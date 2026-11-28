import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { FeedbackTip, Item, PhoneScore, ScoringResult, WordScore } from '../api/types';
import { ClipPlayer } from './playback';
import { firstWordToOpen, phoneDetail, phoneVerdict, sortTips, summarize, VERDICT_META, wordVerdict, type Verdict } from './verdict';
import styles from './Results.module.css';

export interface ResultsViewProps {
  result: ScoringResult;
  feedback: FeedbackTip[];
  /** The learner's recording; null when it is not in memory (for example after a reload). */
  recording: Blob | null;
  item: Item | null;
  accent: 'us' | 'uk';
  onTryAgain: () => void;
  onNext: () => void;
  player?: Pick<ClipPlayer, 'playBlob' | 'playUrl' | 'stop' | 'close'>;
  /** Phase 2: streamed coach text, shown under the scores (never blocks them). */
  coach?: ReactNode;
  /** Phase 2: stress dots and pitch contour. */
  prosody?: ReactNode;
  nextLabel?: string;
}

function VerdictIcon({ v }: { v: Verdict }) {
  return <span aria-hidden="true">{VERDICT_META[v].icon}</span>;
}

function phoneAria(p: PhoneScore, v: Verdict): string {
  if (v === 'miss' && p.error === 'substitution' && p.recognized) return `${p.expected}: different sound, you said ${p.recognized}`;
  return `${p.expected}: ${VERDICT_META[v].label}`;
}

function correctionText(p: PhoneScore, v: Verdict): string {
  switch (v) {
    case 'miss':
      return p.error === 'substitution' && p.recognized
        ? `You said ${p.recognized}. Target: ${p.expected}.`
        : `There was an extra sound near ${p.expected}.`;
    case 'missing':
      return `We didn't hear the ${p.expected} sound.`;
    case 'close':
      return `Your ${p.expected} was close. Listen and compare.`;
    case 'unsure':
      return `We're not sure about this ${p.expected}, so there's no verdict.`;
    case 'good':
      return `Your ${p.expected} was clear.`;
  }
}

const SEVERITY_LABEL: Record<FeedbackTip['severity'], string> = { major: 'Main tip', minor: 'Also', info: 'Note' };

export function ResultsView({ result, feedback, recording, item, accent, onTryAgain, onNext, player: injected, coach, prosody, nextLabel = 'Next' }: ResultsViewProps) {
  const [player] = useState(() => injected ?? new ClipPlayer());
  useEffect(() => () => player.close(), [player]);
  const summary = useMemo(() => summarize(result), [result]);
  const [wordIdx, setWordIdx] = useState(() => firstWordToOpen(result));
  const [phoneIdx, setPhoneIdx] = useState<number | null>(() => {
    const w = result.words[firstWordToOpen(result)];
    const i = w ? w.phones.findIndex((p) => ['miss', 'missing', 'close'].includes(phoneVerdict(p))) : -1;
    return i >= 0 ? i : null;
  });
  const [announce, setAnnounce] = useState('');
  const [allTips, setAllTips] = useState(false);
  const [playMsg, setPlayMsg] = useState<string | null>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);

  // Move focus to the result and announce it once (aria-live content set after mount is read reliably).
  useEffect(() => {
    performance.mark?.('cs:results-shown');
    headingRef.current?.focus();
    const t = setTimeout(() => setAnnounce(`Results ready. Overall score ${result.overall_0_100} out of 100. ${summary.lead}`), 50);
    return () => clearTimeout(t);
  }, [result, summary.lead]);

  const word: WordScore | undefined = result.words[wordIdx];
  const phone: PhoneScore | null = word && phoneIdx !== null ? (word.phones[phoneIdx] ?? null) : null;
  const ref = item?.reference_audio.find((r) => r.accent === accent) ?? item?.reference_audio[0] ?? null;
  const tips = sortTips(feedback);
  const shownTips = allTips ? tips : tips.slice(0, 2);

  async function playYours(range?: { startMs: number; endMs: number }, rate = 1) {
    setPlayMsg(null);
    if (!recording) {
      setPlayMsg('Your recording is only kept until you leave this page, so it can’t be played now.');
      return;
    }
    try {
      await player.playBlob(recording, range, rate);
    } catch {
      setPlayMsg('Your recording could not be played in this browser.');
    }
  }
  async function playRef(rate = 1) {
    setPlayMsg(null);
    if (!ref) {
      setPlayMsg('No example recording for this one yet.');
      return;
    }
    try {
      await player.playUrl(ref.url, rate);
    } catch {
      setPlayMsg("The example recording isn't available right now.");
    }
  }

  const segment = phone ?? word;
  const range = segment ? { startMs: segment.start_ms, endMs: segment.end_ms } : undefined;

  function selectWord(i: number) {
    setWordIdx(i);
    setPhoneIdx(null);
  }
  function selectPhone(i: number) {
    setPhoneIdx(i);
    const p = word?.phones[i];
    if (p && recording) void playYours({ startMs: p.start_ms, endMs: p.end_ms });
  }
  function showTip(t: FeedbackTip) {
    if (t.word_index === null || !result.words[t.word_index]) return;
    setWordIdx(t.word_index);
    setPhoneIdx(t.phone_index);
    document.getElementById('word-panel')?.scrollIntoView?.({ block: 'nearest' });
  }

  return (
    <section aria-labelledby="res-h" className={styles.results}>
      <div className="visually-hidden" aria-live="polite" role="status">
        {announce}
      </div>
      <div className="row spread" style={{ alignItems: 'flex-start' }}>
        <div style={{ flex: '1 1 220px' }}>
          <h1 id="res-h" ref={headingRef} tabIndex={-1}>
            {summary.headline}
          </h1>
          <p className="lead">{summary.lead}</p>
        </div>
        <div className={styles.score} role="img" aria-label={`Overall score ${result.overall_0_100} out of 100`}>
          <span className={styles.scoreNum}>{result.overall_0_100}</span>
          <span className={styles.scoreOf}>/ 100</span>
        </div>
      </div>

      <div className={styles.words} lang="en" role="group" aria-label="Words. Choose one to see its sounds.">
        {result.words.map((w, i) => {
          const v = wordVerdict(w);
          return (
            <button
              key={i}
              type="button"
              className={styles.word}
              data-verdict={v}
              aria-expanded={i === wordIdx}
              aria-controls="word-panel"
              aria-label={`${w.text}: ${VERDICT_META[v].label}`}
              onClick={() => selectWord(i)}
            >
              {w.text} {v !== 'good' ? <VerdictIcon v={v} /> : null}
            </button>
          );
        })}
      </div>

      {word ? (
        <div className="card" id="word-panel" style={{ marginTop: 16 }}>
          <h2 className="muted" style={{ margin: '0 0 8px', fontSize: 'var(--font-size-sm)' }}>
            Sounds in the word <span lang="en">{word.text}</span>
          </h2>
          <div className="row" role="group" aria-label={`Sounds in ${word.text}`}>
            {word.phones.map((p, i) => {
              const v = phoneVerdict(p);
              return (
                <button
                  key={i}
                  type="button"
                  className={`${styles.chip} v-${v}`}
                  data-verdict={v}
                  aria-pressed={i === phoneIdx}
                  aria-label={`${phoneAria(p, v)}. Play your ${p.expected}`}
                  onClick={() => selectPhone(i)}
                >
                  <span className={styles.sym}>{p.expected}</span>
                  <small>
                    <VerdictIcon v={v} /> {phoneDetail(p, v)}
                  </small>
                </button>
              );
            })}
          </div>

          <div className={styles.compare}>
            <p style={{ margin: '16px 0 8px' }}>
              {phone ? correctionText(phone, phoneVerdict(phone)) : `Compare the whole word “${word.text}”.`}
            </p>
            <div className="row">
              <button type="button" className="btn small" onClick={() => playRef(1)}>
                <span aria-hidden="true">▶</span> Example
              </button>
              <button type="button" className="btn small" onClick={() => playYours(range)} disabled={!recording}>
                <span aria-hidden="true">▶</span> Yours{phone ? ` (${phone.expected})` : ''}
              </button>
              <button type="button" className="btn small" onClick={() => playRef(0.75)}>
                <span aria-hidden="true">🐢</span> Example, slow
              </button>
              <button type="button" className="btn small" onClick={() => playYours(range, 0.75)} disabled={!recording}>
                <span aria-hidden="true">🐢</span> Yours, slow
              </button>
            </div>
            {!recording ? (
              <p className="muted">Your recording is kept only while this page is open, so it can&apos;t be replayed now.</p>
            ) : null}
            {playMsg ? (
              <p className="muted" role="status">
                {playMsg}
              </p>
            ) : null}
          </div>
        </div>
      ) : null}

      {coach}
      {prosody}

      {tips.length > 0 ? (
        <>
          <h2>{tips.length === 1 ? 'Your tip' : 'Your tips'}</h2>
          <ol className={styles.tips}>
            {shownTips.map((t, i) => (
              <li key={i} className="card" data-severity={t.severity}>
                <span className={`badge ${t.severity === 'major' ? 'v-close' : 'v-unsure'}`}>{SEVERITY_LABEL[t.severity]}</span>
                <p style={{ margin: '8px 0' }}>{t.message}</p>
                {t.word_index !== null && result.words[t.word_index] ? (
                  <button type="button" className="btn small" onClick={() => showTip(t)}>
                    Show me in “{result.words[t.word_index].text}”
                  </button>
                ) : null}
              </li>
            ))}
          </ol>
          {tips.length > 2 ? (
            <button type="button" className="btn small" aria-expanded={allTips} onClick={() => setAllTips((v) => !v)}>
              {allTips ? 'Show fewer tips' : `Show all ${tips.length} tips`}
            </button>
          ) : null}
        </>
      ) : null}

      <h2 className="visually-hidden">Key</h2>
      <ul className={styles.legend} aria-label="Key">
        {(['good', 'close', 'miss', 'missing', 'unsure'] as Verdict[]).map((v) => (
          <li key={v} className={`badge v-${v}`}>
            <VerdictIcon v={v} /> {VERDICT_META[v].label}
          </li>
        ))}
      </ul>

      <div className="actions">
        <button type="button" className="btn" onClick={onTryAgain}>
          Try again
        </button>
        <button type="button" className="btn primary" onClick={onNext}>
          {nextLabel}
        </button>
      </div>
    </section>
  );
}
