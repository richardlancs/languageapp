import { useEffect, useId, useLayoutEffect, useRef, useState, type PointerEvent } from 'react';
import { ApiError, api, call } from '../api/client';
import type { ProsodyDetail, ScoringResult, WordScore } from '../api/types';
import { contourPath, contourSummary, layoutAxisLabels, pitchRange, stressSentence, stressWords, wordPitch, type StressVerdict, type StressWord } from './prosody';
import styles from './Prosody.module.css';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { Icon, type IconName } from '../components/Icon';

/** GET /v1/attempts/{id}/prosody; `null` when there is none (404). */
export async function fetchProsody(attemptId: string): Promise<ProsodyDetail | null> {
  try {
    return await call(api.GET('/v1/attempts/{attempt_id}/prosody', { params: { path: { attempt_id: attemptId } } }));
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) return null;
    throw e;
  }
}

const STRESS_META: Record<StressVerdict, { icon: IconName; readonly label: string; cls: string }> = {
  good: { icon: 'check', get label() { return t('prosody.verdict.good'); }, cls: 'v-good' },
  miss: { icon: 'swap', get label() { return t('prosody.verdict.miss'); }, cls: 'v-close' },
  unsure: { icon: 'question', get label() { return t('prosody.verdict.unsure'); }, cls: 'v-unsure' },
};

function Dot({ kind }: { kind: 'primary' | 'secondary' | 'none' | 'unknown' }) {
  return <span className={styles.dot} data-kind={kind} />;
}

/** Expected vs detected stress per syllable: big filled dot = stressed, small ring = unstressed. */
export function StressDots({ word }: { word: StressWord }) {
  const meta = STRESS_META[word.verdict];
  const cols = { gridTemplateColumns: `max-content repeat(${word.syllables.length}, minmax(28px, max-content))` };
  return (
    <li className={styles.stressWord} data-verdict={word.verdict}>
      <h4 lang="en" className={styles.stressTitle}>
        {word.text}
      </h4>
      <p className="visually-hidden">{stressSentence(word)}</p>
      <div className={styles.dotGrid} style={cols} aria-hidden="true">
        <span className={styles.rowLabel}>{t('prosody.dots.target')}</span>
        {word.syllables.map((s, i) => (
          <Dot key={`e${i}`} kind={i === word.expectedIndex ? 'primary' : s.expected === 2 ? 'secondary' : 'none'} />
        ))}
        <span className={styles.rowLabel}>{t('prosody.dots.you')}</span>
        {word.syllables.map((_, i) => (
          <Dot key={`d${i}`} kind={word.detectedIndex === null ? 'unknown' : i === word.detectedIndex ? 'primary' : 'none'} />
        ))}
        <span />
        {word.syllables.map((s, i) => (
          <span key={`l${i}`} className={styles.sylLabel}>
            {s.label}
          </span>
        ))}
      </div>
      <span className={`badge ${meta.cls}`}>
        <Icon name={meta.icon} /> {meta.label}
      </span>
    </li>
  );
}

export function SentenceStress({ words, expected, detected }: { words: WordScore[]; expected: number; detected: number | null }) {
  const target = words[expected]?.text;
  if (!target) return null;
  const yours = detected !== null ? words[detected]?.text : undefined;
  const correct = detected === expected;
  const text = correct
    ? t('prosody.sentence.good', { target })
    : yours
      ? t('prosody.sentence.miss', { target, yours })
      : t('prosody.sentence.unknown', { target });
  return (
    <div>
      <h3 className={styles.h3}>{t('skill.stressSentence')}</h3>
      <p className={styles.sentence} lang="en" aria-hidden="true">
        {words.map((w, i) => (
          <span key={i} className={styles.sWord} data-expected={i === expected || undefined} data-detected={i === detected || undefined}>
            <span>{w.text}</span>
            <small>
              {i === expected ? (
                <>
                  <Icon name="stress-main" /> {t('prosody.sentence.main')}
                </>
              ) : ''}
              {i === expected && i === detected ? ' · ' : ''}
              {i === detected ? (
                <>
                  <Icon name="dot" /> {t('prosody.sentence.you')}
                </>
              ) : ''}
            </small>
          </span>
        ))}
      </p>
      <p>
        <span className={`badge ${correct ? 'v-good' : 'v-close'}`}>
          <Icon name={correct ? 'check' : 'swap'} /> {correct ? t('prosody.sentence.right') : t('prosody.sentence.different')}
        </span>{' '}
        {text}
      </p>
    </div>
  );
}

/** Width in px of an element, kept up to date; `fallback` before it is measured (and in tests). */
function useWidth<T extends HTMLElement>(fallback: number) {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(fallback);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const read = () => setWidth(el.getBoundingClientRect().width || fallback);
    read();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, [fallback]);
  return [ref, width] as const;
}

const W = 600;
const H = 170;
const PAD = { l: 44, r: 8, t: 10, b: 10 };

/** Learner (solid) vs reference (dashed) F0 over time, with word boundaries. */
export function PitchContour({ detail, words }: { detail: ProsodyDetail; words: WordScore[] }) {
  useT();
  const id = useId();
  const [hover, setHover] = useState<number | null>(null);
  const [plotRef, plotPx] = useWidth<HTMLDivElement>(W);
  const n = detail.learner_f0_hz.length;
  const range = pitchRange(detail.learner_f0_hz, detail.reference_f0_hz);
  if (!range || n < 2) return null;
  const pad = Math.max(10, (range[1] - range[0]) * 0.15);
  const [lo, hi] = [Math.floor((range[0] - pad) / 10) * 10, Math.ceil((range[1] + pad) / 10) * 10];
  const x = (i: number) => PAD.l + (i / (n - 1)) * (W - PAD.l - PAD.r);
  const y = (hz: number) => PAD.t + (1 - (hz - lo) / (hi - lo)) * (H - PAD.t - PAD.b);
  const xMs = (ms: number) => x(Math.min(n - 1, ms / detail.frame_ms));
  const ticks = [lo, Math.round((lo + hi) / 2), hi];
  const summary = contourSummary(detail);
  const yoursByWord = wordPitch(words, detail.frame_ms, detail.learner_f0_hz);
  const refByWord = wordPitch(words, detail.frame_ms, detail.reference_f0_hz);
  const hasRef = !!detail.reference_f0_hz;
  // Word labels sit under the middle of their segment; crowded ones drop to a second or third row.
  const axis = layoutAxisLabels(
    words.map((w) => w.text),
    words.map((w) => [xMs(w.start_ms) / W, xMs(w.end_ms) / W]),
    plotPx,
  );
  const axisRows = axis.reduce((m, l) => Math.max(m, l.row + 1), 1);

  function onMove(e: PointerEvent<SVGSVGElement>) {
    const box = e.currentTarget.getBoundingClientRect();
    const px = ((e.clientX - box.left) / box.width) * W;
    setHover(Math.max(0, Math.min(n - 1, Math.round(((px - PAD.l) / (W - PAD.l - PAD.r)) * (n - 1)))));
  }
  const fmt = (v: number | null | undefined) => (v === null || v === undefined ? t('prosody.contour.noVoice') : t('prosody.contour.hz', { hz: Math.round(v) }));

  return (
    <figure className={styles.contour} aria-labelledby={`${id}-cap`}>
      <h3 className={styles.h3} id={`${id}-cap`}>
        {t('prosody.contour.title')}
      </h3>
      <ul className={styles.legend} aria-label={t('prosody.contour.lines')}>
        <li>
          <span className={styles.swatch} data-series="you" aria-hidden="true" /> {t('prosody.contour.yoursSolid')}
        </li>
        {hasRef ? (
          <li>
            <span className={styles.swatch} data-series="ref" aria-hidden="true" /> {t('prosody.contour.exampleDashed')}
          </li>
        ) : null}
      </ul>
      <div className={styles.plot} ref={plotRef}>
        <svg
          viewBox={`0 0 ${W} ${H}`}
          role="img"
          aria-label={summary}
          className={styles.svg}
          onPointerMove={onMove}
          onPointerLeave={() => setHover(null)}
        >
          {ticks.map((tick) => (
            <g key={tick}>
              <line x1={PAD.l} x2={W - PAD.r} y1={y(tick)} y2={y(tick)} className={styles.grid} />
              <text x={PAD.l - 6} y={y(tick) + 4} textAnchor="end" className={styles.axis}>
                {tick}
              </text>
            </g>
          ))}
          {words.map((w, i) => (
            <line key={i} x1={xMs(w.start_ms)} x2={xMs(w.start_ms)} y1={PAD.t} y2={H - PAD.b} className={styles.boundary} />
          ))}
          {hasRef ? <path d={contourPath(detail.reference_f0_hz ?? [], x, y)} className={styles.ref} /> : null}
          <path d={contourPath(detail.learner_f0_hz, x, y)} className={styles.you} />
          {hover !== null ? <line x1={x(hover)} x2={x(hover)} y1={PAD.t} y2={H - PAD.b} className={styles.cross} /> : null}
        </svg>
        <div className={styles.wordAxis} aria-hidden="true" lang="en" style={{ height: axisRows * 18 }}>
          {words.map((w, i) => (
            <span key={i} style={{ left: `${axis[i].centre * 100}%`, top: axis[i].row * 18 }}>
              {w.text}
            </span>
          ))}
        </div>
      </div>
      <p className={styles.readout} aria-hidden="true">
        {hover !== null
          ? hasRef
            ? t('prosody.contour.readoutRef', { s: (hover * detail.frame_ms) / 1000, yours: fmt(detail.learner_f0_hz[hover]), ref: fmt(detail.reference_f0_hz?.[hover]) })
            : t('prosody.contour.readout', { s: (hover * detail.frame_ms) / 1000, yours: fmt(detail.learner_f0_hz[hover]) })
          : t('prosody.contour.hint')}
      </p>
      <figcaption>{summary}</figcaption>
      <details className={styles.details}>
        <summary>{t('prosody.contour.table')}</summary>
        <table className={styles.table}>
          <thead>
            <tr>
              <th scope="col">{t('prosody.contour.word')}</th>
              <th scope="col">{t('results.play.yours')}</th>
              {hasRef ? <th scope="col">{t('results.play.example')}</th> : null}
            </tr>
          </thead>
          <tbody>
            {words.map((w, i) => (
              <tr key={i}>
                <th scope="row" lang="en">
                  {w.text}
                </th>
                <td>{fmt(yoursByWord[i])}</td>
                {hasRef ? <td>{fmt(refByWord[i])}</td> : null}
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </figure>
  );
}

const SUBSCORES: { key: 'lexical_stress_0_100' | 'sentence_stress_0_100' | 'rhythm_0_100' | 'intonation_0_100'; readonly label: string }[] = [
  { key: 'lexical_stress_0_100', get label() { return t('skill.stressLexical'); } },
  { key: 'sentence_stress_0_100', get label() { return t('skill.stressSentence'); } },
  { key: 'rhythm_0_100', get label() { return t('prosody.rhythm'); } },
  { key: 'intonation_0_100', get label() { return t('prosody.intonation'); } },
];

type SubscoreKey = (typeof SUBSCORES)[number]['key'];

/**
 * Which numbers to show in the score grid. A missing (unmeasured) score is never shown as 0, and
 * word stress is left out when the per-word stress verdicts below already say it in words: for a
 * single word the share is all or nothing, and "0 / 100" under a good result reads as a failure.
 */
export function visibleSubscores(prosody: ScoringResult['prosody'], perWordStressShown: boolean): { key: SubscoreKey; label: string; value: number }[] {
  if (!prosody) return [];
  return SUBSCORES.flatMap((s) => {
    const v = prosody[s.key];
    if (v === null || v === undefined || !Number.isFinite(v)) return [];
    if (s.key === 'lexical_stress_0_100' && perWordStressShown) return [];
    return [{ key: s.key, label: s.label, value: v }];
  });
}

export interface ProsodyPanelProps {
  attemptId: string;
  result: ScoringResult;
  fetch?: (attemptId: string) => Promise<ProsodyDetail | null>;
}

/** Stress and intonation under the results: stress dots, sentence stress and the pitch contour. */
export function ProsodyPanel({ attemptId, result, fetch = fetchProsody }: ProsodyPanelProps) {
  useT();
  const [loaded, setLoaded] = useState<{ id: string; detail: ProsodyDetail | null } | null>(null);
  const detail = loaded?.id === attemptId ? loaded.detail : null;

  useEffect(() => {
    let cancelled = false;
    fetch(attemptId)
      .then((d) => !cancelled && setLoaded({ id: attemptId, detail: d }))
      .catch(() => !cancelled && setLoaded({ id: attemptId, detail: null }));
    return () => {
      cancelled = true;
    };
  }, [attemptId, fetch]);

  const stress = stressWords(result, detail);
  const nuclear = detail?.nuclear_stress ?? null;
  const scores = visibleSubscores(result.prosody, stress.length > 0);
  if (!stress.length && !nuclear && !detail && !scores.length) return null;

  return (
    <section className={`card ${styles.panel}`} aria-labelledby="prosody-h">
      <h2 id="prosody-h" style={{ margin: '0 0 8px', fontSize: 'var(--font-size-md)' }}>
        {t('prosody.title')}
      </h2>
      {scores.length ? (
        <dl className={styles.scores}>
          {scores.map((s) => (
            <div key={s.key}>
              <dt>{s.label}</dt>
              <dd>
                {s.value}
                <small> / 100</small>
              </dd>
            </div>
          ))}
        </dl>
      ) : null}
      {scores.some((s) => s.value === 0) ? <p className="muted">{t('prosody.zeroNote')}</p> : null}
      {stress.length ? (
        <>
          <h3 className={styles.h3}>{t('skill.stressLexical')}</h3>
          <ul className={styles.stressList} aria-label={t('prosody.perWord')}>
            {stress.map((w) => (
              <StressDots key={w.wordIndex} word={w} />
            ))}
          </ul>
          <p className="muted" style={{ fontSize: 'var(--font-size-xs)' }}>
            {t('prosody.dots.legend')}
          </p>
        </>
      ) : null}
      {nuclear ? <SentenceStress words={result.words} expected={nuclear.expected_word_index} detected={nuclear.detected_word_index} /> : null}
      {detail ? <PitchContour detail={detail} words={result.words} /> : null}
    </section>
  );
}
