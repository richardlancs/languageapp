import { useEffect, useId, useState, type PointerEvent } from 'react';
import { ApiError, api, call } from '../api/client';
import type { ProsodyDetail, ScoringResult, WordScore } from '../api/types';
import { contourPath, contourSummary, pitchRange, stressSentence, stressWords, wordPitch, type StressVerdict, type StressWord } from './prosody';
import styles from './Prosody.module.css';

/** GET /v1/attempts/{id}/prosody; `null` when there is none (404). */
export async function fetchProsody(attemptId: string): Promise<ProsodyDetail | null> {
  try {
    return await call(api.GET('/v1/attempts/{attempt_id}/prosody', { params: { path: { attempt_id: attemptId } } }));
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) return null;
    throw e;
  }
}

const STRESS_META: Record<StressVerdict, { icon: string; label: string; cls: string }> = {
  good: { icon: '✓', label: 'Stress in the right place', cls: 'v-good' },
  miss: { icon: '↔', label: 'Stress on a different syllable', cls: 'v-close' },
  unsure: { icon: '?', label: 'Not sure, no verdict', cls: 'v-unsure' },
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
        <span className={styles.rowLabel}>Target</span>
        {word.syllables.map((s, i) => (
          <Dot key={`e${i}`} kind={i === word.expectedIndex ? 'primary' : s.expected === 2 ? 'secondary' : 'none'} />
        ))}
        <span className={styles.rowLabel}>You</span>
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
        <span aria-hidden="true">{meta.icon}</span> {meta.label}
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
    ? `You put the main stress on “${target}”, like the example.`
    : yours
      ? `The main stress belongs on “${target}”. You stressed “${yours}”.`
      : `The main stress belongs on “${target}”. We couldn't tell where you put it.`;
  return (
    <div>
      <h3 className={styles.h3}>Sentence stress</h3>
      <p className={styles.sentence} lang="en" aria-hidden="true">
        {words.map((w, i) => (
          <span key={i} className={styles.sWord} data-expected={i === expected || undefined} data-detected={i === detected || undefined}>
            <span>{w.text}</span>
            <small>
              {i === expected ? '▲ main' : ''}
              {i === expected && i === detected ? ' · ' : ''}
              {i === detected ? '● you' : ''}
            </small>
          </span>
        ))}
      </p>
      <p>
        <span className={`badge ${correct ? 'v-good' : 'v-close'}`}>
          <span aria-hidden="true">{correct ? '✓' : '↔'}</span> {correct ? 'Right word' : 'Different word'}
        </span>{' '}
        {text}
      </p>
    </div>
  );
}

const W = 600;
const H = 170;
const PAD = { l: 44, r: 8, t: 10, b: 10 };

/** Learner (solid) vs reference (dashed) F0 over time, with word boundaries. */
export function PitchContour({ detail, words }: { detail: ProsodyDetail; words: WordScore[] }) {
  const id = useId();
  const [hover, setHover] = useState<number | null>(null);
  const n = detail.learner_f0_hz.length;
  const range = pitchRange(detail.learner_f0_hz, detail.reference_f0_hz);
  if (!range || n < 2) return null;
  const pad = Math.max(10, (range[1] - range[0]) * 0.15);
  const [lo, hi] = [Math.floor((range[0] - pad) / 10) * 10, Math.ceil((range[1] + pad) / 10) * 10];
  const x = (i: number) => PAD.l + (i / (n - 1)) * (W - PAD.l - PAD.r);
  const y = (hz: number) => PAD.t + (1 - (hz - lo) / (hi - lo)) * (H - PAD.t - PAD.b);
  const xMs = (ms: number) => x(Math.min(n - 1, ms / detail.frame_ms));
  const pct = (px: number) => `${(px / W) * 100}%`;
  const ticks = [lo, Math.round((lo + hi) / 2), hi];
  const summary = contourSummary(detail);
  const yoursByWord = wordPitch(words, detail.frame_ms, detail.learner_f0_hz);
  const refByWord = wordPitch(words, detail.frame_ms, detail.reference_f0_hz);
  const hasRef = !!detail.reference_f0_hz;

  function onMove(e: PointerEvent<SVGSVGElement>) {
    const box = e.currentTarget.getBoundingClientRect();
    const px = ((e.clientX - box.left) / box.width) * W;
    setHover(Math.max(0, Math.min(n - 1, Math.round(((px - PAD.l) / (W - PAD.l - PAD.r)) * (n - 1)))));
  }
  const fmt = (v: number | null | undefined) => (v === null || v === undefined ? 'no voice' : `${Math.round(v)} Hz`);

  return (
    <figure className={styles.contour} aria-labelledby={`${id}-cap`}>
      <h3 className={styles.h3} id={`${id}-cap`}>
        Pitch: yours vs. the example
      </h3>
      <ul className={styles.legend} aria-label="Lines">
        <li>
          <span className={styles.swatch} data-series="you" aria-hidden="true" /> Yours (solid)
        </li>
        {hasRef ? (
          <li>
            <span className={styles.swatch} data-series="ref" aria-hidden="true" /> Example (dashed)
          </li>
        ) : null}
      </ul>
      <div className={styles.plot}>
        <svg
          viewBox={`0 0 ${W} ${H}`}
          role="img"
          aria-label={summary}
          className={styles.svg}
          onPointerMove={onMove}
          onPointerLeave={() => setHover(null)}
        >
          {ticks.map((t) => (
            <g key={t}>
              <line x1={PAD.l} x2={W - PAD.r} y1={y(t)} y2={y(t)} className={styles.grid} />
              <text x={PAD.l - 6} y={y(t) + 4} textAnchor="end" className={styles.axis}>
                {t}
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
        <div className={styles.wordAxis} aria-hidden="true" lang="en">
          {words.map((w, i) => (
            <span key={i} style={{ left: pct(xMs(w.start_ms)), width: pct(xMs(w.end_ms) - xMs(w.start_ms)) }}>
              {w.text}
            </span>
          ))}
        </div>
      </div>
      <p className={styles.readout} aria-hidden="true">
        {hover !== null
          ? `${(hover * detail.frame_ms) / 1000}s · Yours ${fmt(detail.learner_f0_hz[hover])}${hasRef ? ` · Example ${fmt(detail.reference_f0_hz?.[hover])}` : ''}`
          : 'Hz, low to high. Point at the chart to read values.'}
      </p>
      <figcaption>{summary}</figcaption>
      <details className={styles.details}>
        <summary>Pitch by word (table)</summary>
        <table className={styles.table}>
          <thead>
            <tr>
              <th scope="col">Word</th>
              <th scope="col">Yours</th>
              {hasRef ? <th scope="col">Example</th> : null}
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

const SUBSCORES: { key: 'lexical_stress_0_100' | 'sentence_stress_0_100' | 'rhythm_0_100' | 'intonation_0_100'; label: string }[] = [
  { key: 'lexical_stress_0_100', label: 'Word stress' },
  { key: 'sentence_stress_0_100', label: 'Sentence stress' },
  { key: 'rhythm_0_100', label: 'Rhythm' },
  { key: 'intonation_0_100', label: 'Intonation' },
];

export interface ProsodyPanelProps {
  attemptId: string;
  result: ScoringResult;
  fetch?: (attemptId: string) => Promise<ProsodyDetail | null>;
}

/** Stress and intonation under the results: stress dots, sentence stress and the pitch contour. */
export function ProsodyPanel({ attemptId, result, fetch = fetchProsody }: ProsodyPanelProps) {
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
  const scores = result.prosody ? SUBSCORES.filter((s) => result.prosody?.[s.key] !== null && result.prosody?.[s.key] !== undefined) : [];
  if (!stress.length && !nuclear && !detail && !scores.length) return null;

  return (
    <section className={`card ${styles.panel}`} aria-labelledby="prosody-h">
      <h2 id="prosody-h" style={{ margin: '0 0 8px', fontSize: 'var(--font-size-md)' }}>
        Stress and intonation
      </h2>
      {scores.length ? (
        <dl className={styles.scores}>
          {scores.map((s) => (
            <div key={s.key}>
              <dt>{s.label}</dt>
              <dd>
                {result.prosody?.[s.key]}
                <small> / 100</small>
              </dd>
            </div>
          ))}
        </dl>
      ) : null}
      {stress.length ? (
        <>
          <h3 className={styles.h3}>Word stress</h3>
          <ul className={styles.stressList} aria-label="Word stress per word">
            {stress.map((w) => (
              <StressDots key={w.wordIndex} word={w} />
            ))}
          </ul>
          <p className="muted" style={{ fontSize: 'var(--font-size-xs)' }}>
            Big filled dot: stressed syllable. Small ring: unstressed.
          </p>
        </>
      ) : null}
      {nuclear ? <SentenceStress words={result.words} expected={nuclear.expected_word_index} detected={nuclear.detected_word_index} /> : null}
      {detail ? <PitchContour detail={detail} words={result.words} /> : null}
    </section>
  );
}
