import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { FeedbackTip, Item, PhoneScore, ScoringResult, WordScore } from '../api/types';
import { ClipPlayer } from './playback';
import { firstWordToOpen, phoneDetail, phoneVerdict, sortTips, summarize, VERDICT_META, wordVerdict, type Verdict } from './verdict';
import styles from './Results.module.css';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';

/** A translated sentence with one inline element: returns the text before and after it. */
function around(id: string, values: Record<string, string | number> = {}): [string, string] {
  const [a, b = ''] = t(id, { ...values, slot: '\u0000' }).split('\u0000');
  return [a, b];
}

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
  if (v === 'miss' && p.error === 'substitution' && p.recognized) return t('results.phoneAria.said', { expected: p.expected, recognized: p.recognized });
  return t('results.phoneAria.verdict', { expected: p.expected, verdict: VERDICT_META[v].label });
}

function correctionText(p: PhoneScore, v: Verdict): string {
  switch (v) {
    case 'miss':
      return p.error === 'substitution' && p.recognized
        ? t('results.correction.said', { recognized: p.recognized, expected: p.expected })
        : t('results.correction.extra', { expected: p.expected });
    case 'missing':
      return t('results.correction.missing', { expected: p.expected });
    case 'close':
      return t('results.correction.close', { expected: p.expected });
    case 'unsure':
      return t('results.correction.unsure', { expected: p.expected });
    case 'good':
      return t('results.correction.good', { expected: p.expected });
  }
}

const SEVERITY_LABEL: Record<FeedbackTip['severity'], string> = {
  get major() { return t('results.severity.major'); },
  get minor() { return t('results.severity.minor'); },
  get info() { return t('results.severity.info'); },
};

export function ResultsView({ result, feedback, recording, item, accent, onTryAgain, onNext, player: injected, coach, prosody, nextLabel }: ResultsViewProps) {
  useT();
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
    const timer = setTimeout(() => setAnnounce(t('results.announce', { score: result.overall_0_100, lead: summary.lead })), 50);
    return () => clearTimeout(timer);
  }, [result, summary.lead]);

  const word: WordScore | undefined = result.words[wordIdx];
  const phone: PhoneScore | null = word && phoneIdx !== null ? (word.phones[phoneIdx] ?? null) : null;
  const ref = item?.reference_audio.find((r) => r.accent === accent) ?? item?.reference_audio[0] ?? null;
  const tips = sortTips(feedback);
  const shownTips = allTips ? tips : tips.slice(0, 2);

  async function playYours(range?: { startMs: number; endMs: number }, rate = 1) {
    setPlayMsg(null);
    if (!recording) {
      setPlayMsg(t('results.play.notKept'));
      return;
    }
    try {
      await player.playBlob(recording, range, rate);
    } catch {
      setPlayMsg(t('results.play.failed'));
    }
  }
  async function playRef(rate = 1) {
    setPlayMsg(null);
    if (!ref) {
      setPlayMsg(t('practice.ref.none'));
      return;
    }
    try {
      await player.playUrl(ref.url, rate);
    } catch {
      setPlayMsg(t('results.play.refUnavailable'));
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
  function showTip(tip: FeedbackTip) {
    if (tip.word_index === null || !result.words[tip.word_index]) return;
    setWordIdx(tip.word_index);
    setPhoneIdx(tip.phone_index);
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
        <div className={styles.score} role="img" aria-label={t('results.scoreAria', { score: result.overall_0_100 })}>
          <span className={styles.scoreNum}>{result.overall_0_100}</span>
          <span className={styles.scoreOf}>/ 100</span>
        </div>
      </div>

      <div className={styles.words} lang="en" role="group" aria-label={t('results.wordsAria')}>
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
              aria-label={t('results.wordAria', { word: w.text, verdict: VERDICT_META[v].label })}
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
            {around('results.soundsInWord')[0]}
            <span lang="en">{word.text}</span>
            {around('results.soundsInWord')[1]}
          </h2>
          <div className="row" role="group" aria-label={t('results.soundsInAria', { word: word.text })}>
            {word.phones.map((p, i) => {
              const v = phoneVerdict(p);
              return (
                <button
                  key={i}
                  type="button"
                  className={`${styles.chip} v-${v}`}
                  data-verdict={v}
                  aria-pressed={i === phoneIdx}
                  // Accessible name starts with the visible text (WCAG 2.5.3 label-in-name).
                  aria-label={t('results.chipAria', { aria: `${p.expected} ${phoneDetail(p, v)}. ${phoneAria(p, v)}`, expected: p.expected })}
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
              {phone ? correctionText(phone, phoneVerdict(phone)) : t('results.compareWord', { word: word.text })}
            </p>
            <div className="row">
              <button type="button" className="btn small" onClick={() => playRef(1)}>
                <span aria-hidden="true">▶</span> {t('results.play.example')}
              </button>
              <button type="button" className="btn small" onClick={() => playYours(range)} disabled={!recording}>
                <span aria-hidden="true">▶</span> {phone ? t('results.play.yoursPhone', { phone: phone.expected }) : t('results.play.yours')}
              </button>
              <button type="button" className="btn small" onClick={() => playRef(0.75)}>
                <span aria-hidden="true">🐢</span> {t('results.play.exampleSlow')}
              </button>
              <button type="button" className="btn small" onClick={() => playYours(range, 0.75)} disabled={!recording}>
                <span aria-hidden="true">🐢</span> {t('results.play.yoursSlow')}
              </button>
            </div>
            {!recording ? (
              <p className="muted">{t('results.play.keptNote')}</p>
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
          <h2>{t('results.tips.title', { count: tips.length })}</h2>
          <ol className={styles.tips}>
            {shownTips.map((tip, i) => (
              <li key={i} className="card" data-severity={tip.severity}>
                <span className={`badge ${tip.severity === 'major' ? 'v-close' : 'v-unsure'}`}>{SEVERITY_LABEL[tip.severity]}</span>
                <p style={{ margin: '8px 0' }}>{tip.message}</p>
                {tip.word_index !== null && result.words[tip.word_index] ? (
                  <button type="button" className="btn small" onClick={() => showTip(tip)}>
                    {t('results.tips.showIn', { word: result.words[tip.word_index].text })}
                  </button>
                ) : null}
              </li>
            ))}
          </ol>
          {tips.length > 2 ? (
            <button type="button" className="btn small" aria-expanded={allTips} onClick={() => setAllTips((v) => !v)}>
              {allTips ? t('results.tips.fewer') : t('results.tips.all', { count: tips.length })}
            </button>
          ) : null}
        </>
      ) : null}

      <h2 className="visually-hidden">{t('results.key')}</h2>
      <ul className={styles.legend} aria-label={t('results.key')}>
        {(['good', 'close', 'miss', 'missing', 'unsure'] as Verdict[]).map((v) => (
          <li key={v} className={`badge v-${v}`}>
            <VerdictIcon v={v} /> {VERDICT_META[v].label}
          </li>
        ))}
      </ul>

      <div className="actions">
        <button type="button" className="btn" onClick={onTryAgain}>
          {t('common.tryAgain')}
        </button>
        <button type="button" className="btn primary" onClick={onNext}>
          {nextLabel ?? t('common.next')}
        </button>
      </div>
    </section>
  );
}
