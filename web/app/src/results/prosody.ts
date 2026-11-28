import type { ProsodyDetail, ScoringResult, WordScore } from '../api/types';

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

const ORDINAL = ['first', 'second', 'third', 'fourth', 'fifth', 'sixth', 'seventh', 'eighth'];
export const ordinal = (i: number) => ORDINAL[i] ?? `${i + 1}th`;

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
    groups[k].push(p.expected);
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
  const target = `“${w.text}”: the stress belongs on the ${ordinal(w.expectedIndex)} of ${w.syllables.length} syllables.`;
  if (w.verdict === 'unsure') return `${target} We're not sure where you put it, so there's no verdict.`;
  if (w.verdict === 'good') return `${target} You stressed it there too.`;
  return `${target} You stressed the ${ordinal(w.detectedIndex ?? 0)}.`;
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
  if (!yours) return 'Pitch: not enough voiced sound to draw a contour.';
  if (!ref) return `Your pitch ${yours} at the end.`;
  return yours === ref ? `Your pitch ${yours} at the end, like the example.` : `At the end your pitch ${yours}; the example ${ref}.`;
}
