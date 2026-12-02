import type { ProsodyDetail, ScoringResult, WordScore } from '../api/types';
import { t } from '../i18n/i18n';
import { ipaOf } from '../i18n/phones';

/** Below this `StressScore.confidence` the client shows no verdict (OpenAPI). */
export const STRESS_CONFIDENCE_MIN = 0.5;

export type StressVerdict = 'good' | 'miss' | 'unsure';

export interface StressSyllable {
  /** Phones of the syllable ("F OW"), or its number when the timing is unknown. */
  label: string;
  /** CMUdict digit: 1 primary, 2 secondary, 0 none. */
  expected: 0 | 1 | 2;
  detected: boolean;
}

export interface StressWord {
  wordIndex: number;
  text: string;
  syllables: StressSyllable[];
  expectedIndex: number;
  detectedIndex: number | null;
  verdict: StressVerdict;
}

/** "first", "second", ... for a 0-based syllable index (in the UI language). */
export const ordinal = (i: number) => t('prosody.ordinal', { n: String(i + 1) });

function syllablesFromDetail(w: WordScore, wordIndex: number, detail: ProsodyDetail | null): StressSyllable[] | null {
  const syl = detail?.syllables.filter((s) => s.word_index === wordIndex).sort((a, b) => a.syllable_index - b.syllable_index) ?? [];
  if (syl.length < 2) return null;
  // Each phone goes to the syllable its midpoint falls in (the first one if it starts earlier).
  const groups: string[][] = syl.map(() => []);
  for (const p of w.phones) {
    const mid = (p.start_ms + p.end_ms) / 2;
    let k = 0;
    syl.forEach((s, i) => {
      if (s.start_ms <= mid) k = i;
    });
    groups[k].push(ipaOf(p.expected));
  }
  return syl.map((s, i) => ({
    label: groups[i].length ? groups[i].join(' ') : String(i + 1),
    expected: s.expected_stress as 0 | 1 | 2,
    detected: s.detected_primary,
  }));
}

/** Words of two or more syllables with their expected and detected stress, for the stress dots. */
export function stressWords(result: ScoringResult, detail: ProsodyDetail | null): StressWord[] {
  const out: StressWord[] = [];
  result.words.forEach((w, i) => {
    const s = w.stress;
    const fromDetail = syllablesFromDetail(w, i, detail);
    const count = fromDetail?.length ?? s?.syllable_count ?? 0;
    if (count < 2 || (!s && !fromDetail)) return;
    const syllables: StressSyllable[] =
      fromDetail ??
      Array.from({ length: count }, (_, k) => ({ label: String(k + 1), expected: k === s!.expected_syllable ? 1 : 0, detected: k === s!.detected_syllable }));
    const expectedIndex = s?.expected_syllable ?? Math.max(0, syllables.findIndex((x) => x.expected === 1));
    const d = s ? s.detected_syllable : syllables.findIndex((x) => x.detected);
    const unsure = s ? s.confidence < STRESS_CONFIDENCE_MIN : d < 0;
    const detectedIndex = unsure || d < 0 ? null : d;
    const verdict: StressVerdict = detectedIndex === null ? 'unsure' : detectedIndex === expectedIndex ? 'good' : 'miss';
    out.push({ wordIndex: i, text: w.text, syllables, expectedIndex, detectedIndex, verdict });
  });
  return out;
}

export function stressSentence(w: StressWord): string {
  const values = { word: w.text, expected: ordinal(w.expectedIndex), count: w.syllables.length };
  if (w.verdict === 'unsure') return t('prosody.stress.unsure', values);
  if (w.verdict === 'good') return t('prosody.stress.good', values);
  return t('prosody.stress.miss', { ...values, detected: ordinal(w.detectedIndex ?? 0) });
}

/** SVG path for a contour with gaps where it is unvoiced (`null`). */
export function contourPath(values: (number | null)[], x: (i: number) => number, y: (hz: number) => number): string {
  let d = '';
  let pen = false;
  values.forEach((v, i) => {
    if (v === null || !Number.isFinite(v)) {
      pen = false;
      return;
    }
    d += `${pen ? 'L' : 'M'}${x(i).toFixed(1)} ${y(v).toFixed(1)} `;
    pen = true;
  });
  return d.trim();
}

export function pitchRange(...series: ((number | null)[] | null | undefined)[]): [number, number] | null {
  let lo = Infinity;
  let hi = -Infinity;
  for (const s of series) for (const v of s ?? []) if (v !== null && Number.isFinite(v)) [lo, hi] = [Math.min(lo, v), Math.max(hi, v)];
  return lo === Infinity ? null : [lo, hi];
}

export type Direction = 'rises' | 'falls' | 'stays level';

/** Pitch movement over the last third of the voiced frames (> 6 % change counts). */
export function endDirection(values: (number | null)[] | null): Direction | null {
  const voiced = (values ?? []).filter((v): v is number => v !== null && Number.isFinite(v));
  if (voiced.length < 3) return null;
  const from = voiced[Math.floor((voiced.length * 2) / 3) - 1] ?? voiced[0];
  const to = voiced[voiced.length - 1];
  const change = (to - from) / from;
  return change > 0.06 ? 'rises' : change < -0.06 ? 'falls' : 'stays level';
}

/** Mean F0 per word (for the table view of the contour). */
export function wordPitch(words: WordScore[], frameMs: number, values: (number | null)[] | null): (number | null)[] {
  return words.map((w) => {
    const vs = (values ?? []).slice(Math.floor(w.start_ms / frameMs), Math.ceil(w.end_ms / frameMs)).filter((v): v is number => v !== null);
    return vs.length ? Math.round(vs.reduce((a, b) => a + b, 0) / vs.length) : null;
  });
}

export function contourSummary(detail: ProsodyDetail): string {
  const yours = endDirection(detail.learner_f0_hz);
  const ref = endDirection(detail.reference_f0_hz);
  if (!yours) return t('prosody.contour.none');
  if (!ref) return t('prosody.contour.yours', { dir: yours });
  return yours === ref ? t('prosody.contour.same', { dir: yours }) : t('prosody.contour.differ', { dir: yours, refDir: ref });
}

export interface AxisLabel {
  /** Centre of the word's segment, 0..1 of the plot width. */
  centre: number;
  /** 0 is the row under the chart; each further row is one line lower. */
  row: number;
}

/** Rough text width in px of a word label at the axis font size (about 12 px). */
export const labelWidth = (text: string) => Math.max(18, Math.ceil(text.length * 7) + 6);

/**
 * Place one label per word at the middle of its segment and never cut text off (FIX-030). Labels that
 * would touch the previous one on the same row drop to the next row, so every word stays readable on a
 * narrow phone. `spans` are each word's start and end as fractions of the plot width.
 */
export function layoutAxisLabels(texts: string[], spans: [number, number][], plotPx: number, gapPx = 4): AxisLabel[] {
  const rightEdge: number[] = [];
  return texts.map((text, i) => {
    const [a, b] = spans[i] ?? [0, 0];
    const w = labelWidth(text);
    const half = w / 2;
    // Keep the label inside the plot, then find the first row where it does not touch another.
    const px = Math.min(Math.max(((a + b) / 2) * plotPx, half), Math.max(half, plotPx - half));
    let row = 0;
    while (row < rightEdge.length && px - half < rightEdge[row] + gapPx) row++;
    rightEdge[row] = px + half;
    return { centre: plotPx > 0 ? px / plotPx : 0, row };
  });
}
