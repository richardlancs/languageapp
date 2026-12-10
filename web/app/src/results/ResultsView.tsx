import { alignGraphemes } from './graphemes';
import { soundName } from '../courses/wordReason';
import { phoneIpa } from '../i18n/phones';
import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import type { FeedbackTip, Item, PhoneScore, ScoringResult, WordScore } from '../api/types';
import { ClipPlayer } from './playback';
import { firstWordToOpen, phoneDetail, phoneVerdict, retryKind, sortTips, summarize, VERDICT_META, wordVerdict, type RetryKind, type Verdict } from './verdict';
import styles from './Results.module.css';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { Icon } from '../components/Icon';
import { change, type TakeSnapshot } from './previousTake';
import { Link } from 'react-router';

/** Below this signal-to-noise ratio (dB) background noise can hide sound detail (engine guidance). */
const NOISY_SNR_DB = 15;
import { AdviceContext } from './advice';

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
  /** The previous take on this item (P5-UX-6): the score rolls from it and changed sounds flash. */
  previous?: TakeSnapshot | null;
}

function VerdictIcon({ v }: { v: Verdict }) {
  return <Icon name={VERDICT_META[v].icon} />;
}

function phoneAria(p: PhoneScore, v: Verdict): string {
  if (v === 'miss' && p.error === 'substitution' && p.recognized) return t('results.phoneAria.said', { expected: phoneIpa(p.expected), recognized: phoneIpa(p.recognized) });
  return t('results.phoneAria.verdict', { expected: phoneIpa(p.expected), verdict: v === 'close' ? t('verdict.closeLong') : VERDICT_META[v].label });
}

function correctionText(p: PhoneScore, v: Verdict): string {
  switch (v) {
    case 'miss':
      return p.error === 'substitution' && p.recognized
        ? t('results.correction.said', { recognized: phoneIpa(p.recognized), expected: phoneIpa(p.expected) })
        : t('results.correction.extra', { expected: phoneIpa(p.expected) });
    case 'missing':
      return t('results.correction.missing', { expected: phoneIpa(p.expected) });
    case 'close':
      return t('results.correction.close', { expected: phoneIpa(p.expected) });
    case 'unsure':
      return t('results.correction.unsure', { expected: phoneIpa(p.expected) });
    case 'good':
      return t('results.correction.good', { expected: phoneIpa(p.expected) });
  }
}

/** A one-word recording of a sound pair is "partial" too, but the fix is to say both words. */
function retryKey(k: RetryKind, pair: boolean): 'offTarget' | 'partial' | 'partialPair' | 'noSpeech' {
  return k === 'off_target' ? 'offTarget' : k === 'no_speech' ? 'noSpeech' : pair ? 'partialPair' : 'partial';
}

const SEVERITY_LABEL: Record<FeedbackTip['severity'], string> = {
  get major() { return t('results.severity.major'); },
  get minor() { return t('results.severity.minor'); },
  get info() { return t('results.severity.info'); },
};

/** The advice card for a result without a coach: the top tip. */
function AdviceCard({ text }: { text: string }) {
  return (
    <section className="card coach" aria-label={t('results.tips.title', { count: 1 })} style={{ marginTop: 16 }}>
      <p style={{ margin: 0 }} data-testid="advice-text">
        {text}
      </p>
    </section>
  );
}

export function ResultsView({ result, feedback, recording, item, accent, onTryAgain, onNext, player: injected, coach, prosody, nextLabel, previous = null }: ResultsViewProps) {
  useT();
  const [player] = useState(() => injected ?? new ClipPlayer());
  useEffect(() => () => player.close(), [player]);
  const summary = useMemo(() => summarize(result), [result]);
  const retry = retryKind(result);
  const [wordIdx, setWordIdx] = useState(() => firstWordToOpen(result));
  const [phoneIdx, setPhoneIdx] = useState<number | null>(() => {
    const w = result.words[firstWordToOpen(result)];
    const i = w ? w.phones.findIndex((p) => ['miss', 'missing', 'close'].includes(phoneVerdict(p))) : -1;
    return i >= 0 ? i : null;
  });
  const [announce, setAnnounce] = useState('');
  const [allTips, setAllTips] = useState(false);
  // The coach's final text (reported by the coach card), so the tips list never repeats it.
  const [coachText, setCoachText] = useState<string | null>(null);
  const [playMsg, setPlayMsg] = useState<string | null>(null);
  // Which sound is playing, so the matching chip lights up while it is heard (redundancy gain).
  const [playing, setPlaying] = useState<{ word: number; phone: number | null } | null>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);

  // Move focus to the result and announce it once (aria-live content set after mount is read reliably).
  useEffect(() => {
    performance.mark?.('cs:results-shown');
    headingRef.current?.focus();
    const timer = setTimeout(
      () => setAnnounce(retry ? t(`results.retry.${retryKey(retry, item?.type === 'minimal_pair')}.title`) : t('results.announce', { score: result.overall_0_100, lead: summary.lead })),
      50,
    );
    return () => clearTimeout(timer);
  }, [result, summary.lead, retry, item?.type]);

  // Keys: R try again, Enter next (when nothing is focused), 1 example, 2 your take.
  const keys = useRef({ onTryAgain, onNext, playRef: (r: number) => void r, playYours: () => undefined as void });
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || e.repeat || document.querySelector('dialog[open]')) return;
      const el = e.target as HTMLElement | null;
      if (el?.closest('input, textarea, select, [contenteditable]')) return;
      const onControl = !!el?.closest('button, a, summary');
      const k = e.key.toLowerCase();
      if (k === 'r') keys.current.onTryAgain();
      else if (k === 'enter' && !onControl) keys.current.onNext();
      else if (k === '1') keys.current.playRef(1);
      else if (k === '2') keys.current.playYours();
      else return;
      e.preventDefault();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  const word: WordScore | undefined = result.words[wordIdx];
  const [showCodes, setShowCodes] = useState(false);
  const letters = useMemo(() => (word ? alignGraphemes(word.text, word.phones.map((p) => p.expected)) : null), [word]);
  const phone: PhoneScore | null = word && phoneIdx !== null ? (word.phones[phoneIdx] ?? null) : null;
  const ref = item?.reference_audio.find((r) => r.accent === accent) ?? item?.reference_audio[0] ?? null;
  const tips = sortTips(feedback);
  // One advice card: the top tip (or the coach's note, which replaces it). The other tips sit under
  // "Details", minus any the coach text already says.
  const adviceTip = tips[0]?.message ?? null;
  const moreTips = tips.slice(1).filter((tip) => !coachText || !coachText.includes(tip.message));
  const shownTips = allTips ? moreTips : moreTips.slice(0, 2);
  const advice = { tip: adviceTip, report: setCoachText };

  async function playYours(range?: { startMs: number; endMs: number }, rate = 1) {
    setPlayMsg(null);
    if (!recording) {
      setPlayMsg(t('results.play.notKept'));
      return;
    }
    setPlaying({ word: wordIdx, phone: phoneIdx });
    try {
      await player.playBlob(recording, range, rate);
    } catch {
      setPlayMsg(t('results.play.failed'));
    } finally {
      setPlaying(null);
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

  useEffect(() => {
    keys.current = { onTryAgain, onNext, playRef: (r) => void playRef(r), playYours: () => void playYours(range) };
  });

  function selectWord(i: number) {
    setWordIdx(i);
    setPhoneIdx(null);
  }
  function selectPhone(i: number) {
    setPhoneIdx(i);
    const p = word?.phones[i];
    if (p && recording) {
      setPlaying({ word: wordIdx, phone: i });
      player
        .playBlob(recording, { startMs: p.start_ms, endMs: p.end_ms }, 1)
        .catch(() => setPlayMsg(t('results.play.failed')))
        .finally(() => setPlaying(null));
    }
  }
  function showTip(tip: FeedbackTip) {
    if (tip.word_index === null || !result.words[tip.word_index]) return;
    setWordIdx(tip.word_index);
    setPhoneIdx(tip.phone_index);
    document.getElementById('word-panel')?.scrollIntoView?.({ block: 'nearest' });
  }

  if (retry) {
    // The recording did not match the sentence: no score, no word chips. Show the target, let the
    // learner hear it, and offer a way forward (FIX-026).
    const k = retryKey(retry, item?.type === 'minimal_pair');
    const heard = result.utterance_check?.recognised_text?.trim();
    return (
      <section aria-labelledby="res-h" className={styles.results} data-utterance={retry}>
        <div className="visually-hidden" aria-live="polite" role="status">
          {announce}
        </div>
        <h1 id="res-h" ref={headingRef} tabIndex={-1}>
          {t(`results.retry.${k}.title`)}
        </h1>
        <p className="lead">{t(`results.retry.${k}.body`)}</p>
        {item ? (
          <div className={`card ${styles.target}`}>
            <p className="muted" style={{ margin: 0 }}>
              {item.type === 'minimal_pair' ? t('results.retry.words') : t('results.retry.sentence')}
            </p>
            <p className={styles.targetText} lang="en" data-testid="retry-target">
              {item.text}
            </p>
            <button type="button" className="btn small" onClick={() => playRef(1)}>
              <Icon name="play" /> {t('results.retry.listen')}
            </button>
            {playMsg ? (
              <p className="muted" role="status" style={{ margin: 0 }}>
                {playMsg}
              </p>
            ) : null}
            {heard ? (
              <p className="muted" style={{ margin: 0 }}>
                {around('results.retry.heard')[0]}
                <span lang="en">{heard}</span>
                {around('results.retry.heard')[1]}
              </p>
            ) : null}
          </div>
        ) : null}
        <div className={styles.actionBar}>
          <div className="actions">
            <button type="button" className="btn primary" onClick={onTryAgain}>
              {t('common.recordAgain')}
            </button>
            <button type="button" className="btn" onClick={onNext}>
              {nextLabel ?? t('common.next')}
            </button>
          </div>
        </div>
      </section>
    );
  }

  return (
    <section aria-labelledby="res-h" className={styles.results}>
      <div className="visually-hidden" aria-live="polite" role="status">
        {announce}
      </div>
      <div className={styles.layout}>
      <div className={styles.primary}>
      <div className={styles.head}>
        <div style={{ flex: '1 1 220px' }}>
          <h1 id="res-h" ref={headingRef} tabIndex={-1}>
            {summary.headline}
          </h1>
          <p className="lead">{summary.lead}</p>
          {/* Recording quality, from the engine's own measurement: why some sounds may be unjudged. */}
          {result.audio_quality.clipped ? (
            <p className="notice info" data-testid="quality-clipped">
              {t('results.quality.clipped')}
            </p>
          ) : result.audio_quality.snr_db < NOISY_SNR_DB ? (
            <p className="notice info" data-testid="quality-noisy">
              {t('results.quality.noisy')}
            </p>
          ) : null}
        </div>
        {/* The overall score is real, but secondary: the sounds below say what to do. */}
        <div className={styles.score} role="img" aria-label={t('results.scoreAria', { score: result.overall_0_100 })}>
          <span className={styles.scoreLabel} aria-hidden="true">
            {t('results.overall')}
          </span>
          <span>
            {/* A plain number: a counting animation would make a measured score look produced. */}
            <span className={styles.scoreNum}>{result.overall_0_100}</span>
            <span className={styles.scoreOf}>/100</span>
          </span>
          <span className={styles.scoreBar} aria-hidden="true">
            <i style={{ width: `${result.overall_0_100}%` }} />
          </span>
        </div>
      </div>


      <div className={styles.actionBar}>
        <div className="actions">
          <button type="button" className="btn" onClick={onTryAgain} aria-keyshortcuts="R">
            {t('common.tryAgain')}
            <kbd className="kbd-hint" aria-hidden="true">
              R
            </kbd>
          </button>
          <button type="button" className="btn primary" onClick={onNext} aria-keyshortcuts="Enter">
            {nextLabel ?? t('common.next')}
            <kbd className="kbd-hint" aria-hidden="true">
              Enter
            </kbd>
          </button>
        </div>
      </div>
      </div>

      <div className={styles.inspect}>
      <div className={styles.words} lang="en" role="group" aria-label={t('results.wordsAria')}>
        {result.words.map((w, i) => {
          const v = wordVerdict(w);
          const improved = w.phones.some((p, j) => change(previous?.verdicts[i]?.[j], phoneVerdict(p)) === 'better');
          return (
            <button
              key={i}
              type="button"
              className={styles.word}
              data-verdict={v}
              data-changed={improved ? 'better' : undefined}
              aria-expanded={i === wordIdx}
              aria-controls="word-panel"
              aria-label={t('results.wordAria', { word: w.text, verdict: VERDICT_META[v].label })}
              onClick={() => selectWord(i)}
            >
              {/* A dot plus the underline style, not a cross (which reads as "remove"). */}
              {w.text}
              {v !== 'good' ? <span className={styles.wordDot} data-verdict={v} aria-hidden="true" /> : null}
            </button>
          );
        })}
      </div>

      {word ? (
        <div className="card" id="word-panel" style={{ marginTop: 16 }}>
          <p className="caption" style={{ margin: '0 0 var(--space-1)' }}>
            {t('results.measured')}
          </p>
          <h2 className="muted" style={{ margin: '0 0 8px', fontSize: 'var(--font-size-sm)' }}>
            {around('results.soundsInWord')[0]}
            <span lang="en">{word.text}</span>
            {around('results.soundsInWord')[1]}
          </h2>
          <div className="row" role="group" aria-label={t('results.soundsInAria', { word: word.text })}>
            {word.phones.map((p, i) => {
              const v = phoneVerdict(p);
              // Letters from the word by default; ARPAbet codes behind "Show sounds".
              const sym = showCodes ? phoneIpa(p.expected) : (letters?.[i] || soundName(p.expected));
              const moved = change(previous?.verdicts[wordIdx]?.[i], v);
              return (
                <button
                  key={i}
                  type="button"
                  className={`${styles.chip} v-${v}`}
                  data-verdict={v}
                  data-changed={moved ?? undefined}
                  data-playing={playing?.word === wordIdx && playing.phone === i ? 'true' : undefined}
                  style={{ '--i': i } as CSSProperties}
                  aria-pressed={i === phoneIdx}
                  // Accessible name starts with the visible text (WCAG 2.5.3 label-in-name).
                  aria-label={
                    t('results.chipAria', { aria: `${sym} ${phoneDetail(p, v)}. ${phoneAria(p, v)}`, expected: phoneIpa(p.expected) }) +
                    (moved ? `. ${moved === 'better' ? t('results.changed.better') : t('results.changed.worse')}` : '')
                  }
                  onClick={() => selectPhone(i)}
                >
                  <span className={styles.sym} lang={showCodes ? undefined : 'en'} data-codes={showCodes || undefined}>
                    {sym}
                  </span>
                  <small>
                    <VerdictIcon v={v} /> {phoneDetail(p, v)}
                  </small>
                </button>
              );
            })}
          </div>
          <p className={styles.codesToggle}>
            <button type="button" className="link-btn" aria-pressed={showCodes} onClick={() => setShowCodes((x) => !x)}>
              {t('practice.prompt.showSounds')}
            </button>
          </p>

          <div className={styles.compare}>
            <p style={{ margin: '16px 0 8px' }}>
              {phone ? correctionText(phone, phoneVerdict(phone)) : t('results.compareWord', { word: word.text })}
            </p>
            {/* A / B: the example and your take side by side, each with a slow version. Keys 1 and 2. */}
            <div className={styles.ab} role="group" aria-label={t('results.play.compare')}>
              <div className={styles.abSide}>
                <span className={styles.abTag} aria-hidden="true">
                  A
                </span>
                <button type="button" className="btn small" onClick={() => playRef(1)} aria-keyshortcuts="1">
                  <Icon name="play" /> {t('results.play.example')}
                </button>
                <button type="button" className="btn small quiet" onClick={() => playRef(0.75)}>
                  <Icon name="slow" /> {t('results.play.exampleSlow')}
                </button>
              </div>
              <div className={styles.abSide}>
                <span className={styles.abTag} aria-hidden="true">
                  B
                </span>
                <button type="button" className="btn small" onClick={() => playYours(range)} disabled={!recording} aria-keyshortcuts="2">
                  <Icon name="play" /> {t('results.play.yourTake')}
                </button>
                <button type="button" className="btn small quiet" onClick={() => playYours(range, 0.75)} disabled={!recording}>
                  <Icon name="slow" /> {t('results.play.yoursSlow')}
                </button>
              </div>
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

      <details className={styles.details}>
        <summary>{t('results.details.summary')}</summary>
        {prosody}
        {moreTips.length > 0 ? (
          <>
            <h2>{t('results.tips.more')}</h2>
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
            {moreTips.length > 2 ? (
              <button type="button" className="btn small" aria-expanded={allTips} onClick={() => setAllTips((v) => !v)}>
                {allTips ? t('results.tips.fewer') : t('results.tips.all', { count: moreTips.length })}
              </button>
            ) : null}
          </>
        ) : null}

        <h2>{t('results.key')}</h2>
        <ul className={styles.legend} aria-label={t('results.key')}>
          {(['good', 'close', 'miss', 'missing', 'unsure'] as Verdict[]).map((v) => (
            <li key={v} className={`badge v-${v}`}>
              <VerdictIcon v={v} /> {VERDICT_META[v].label}
            </li>
          ))}
        </ul>
        <p className="caption">
          <Link to="/account#feedback">{t('results.strictnessLink')}</Link>
        </p>
      </details>
      </div>

      {/* Interpretation after measurement: the coach note comes below the sounds on phones, beside them on wide screens. */}
      <div className={styles.coachArea}>
        <AdviceContext.Provider value={advice}>
          {coach ?? (adviceTip ? <AdviceCard text={adviceTip} /> : null)}
        </AdviceContext.Provider>
      </div>
      </div>
    </section>
  );
}
