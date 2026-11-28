import { config } from '../config';
import type { FeedbackTip, PhoneScore, ScoringResult, WordScore } from '../api/types';

/**
 * good: clear · close: almost (distortion) · miss: different or extra sound · missing: not heard
 * unsure: confidence below the threshold, so no verdict is shown.
 */
export type Verdict = 'good' | 'close' | 'miss' | 'missing' | 'unsure';

export interface VerdictMeta {
  icon: string;
  /** Legend and screen-reader label. */
  label: string;
}

export const VERDICT_META: Record<Verdict, VerdictMeta> = {
  good: { icon: '✓', label: 'clear' },
  close: { icon: '≈', label: 'almost' },
  miss: { icon: '✗', label: 'different sound' },
  missing: { icon: '–', label: 'not heard' },
  unsure: { icon: '?', label: 'not sure, no verdict' },
};

export function phoneVerdict(p: PhoneScore, threshold: number = config.confidenceThreshold): Verdict {
  if (p.confidence < threshold) return 'unsure';
  switch (p.error) {
    case null:
      return 'good';
    case 'distortion':
      return 'close';
    case 'deletion':
      return 'missing';
    case 'substitution':
    case 'insertion':
      return 'miss';
  }
}

/** Short text under the phone symbol, for example "said S". */
export function phoneDetail(p: PhoneScore, v: Verdict = phoneVerdict(p)): string {
  if (v === 'miss' && p.error === 'substitution' && p.recognized) return `said ${p.recognized}`;
  if (v === 'miss' && p.error === 'insertion') return 'extra sound';
  if (v === 'unsure') return 'unsure';
  return VERDICT_META[v].label;
}

const RANK: Record<Verdict, number> = { miss: 4, missing: 3, close: 2, good: 1, unsure: 0 };

/** The word shows its worst confident verdict; all-unsure words are unsure. */
export function wordVerdict(w: WordScore): Verdict {
  let worst: Verdict = 'unsure';
  for (const p of w.phones) {
    const v = phoneVerdict(p);
    if (RANK[v] > RANK[worst]) worst = v;
  }
  return worst;
}

export function needsWork(v: Verdict): boolean {
  return v === 'miss' || v === 'missing' || v === 'close';
}

export interface ResultSummary {
  clear: number;
  judged: number;
  toWorkOn: number;
  headline: string;
  lead: string;
}

/** Lead with what went well (design principle 3). */
export function summarize(r: ScoringResult): ResultSummary {
  let clear = 0;
  let judged = 0;
  let toWorkOn = 0;
  for (const w of r.words) {
    for (const p of w.phones) {
      const v = phoneVerdict(p);
      if (v === 'unsure') continue;
      judged++;
      if (v === 'good') clear++;
      if (needsWork(v)) toWorkOn++;
    }
  }
  const ratio = judged ? clear / judged : 0;
  const headline =
    judged === 0
      ? 'Thanks! We could not judge these sounds clearly.'
      : toWorkOn === 0
        ? 'Great! Every sound was clear.'
        : ratio >= 0.5
          ? 'Nice! Most sounds were clear.'
          : 'Good effort! Let’s work on a few sounds.';
  const lead =
    judged === 0
      ? 'Try again somewhere a little quieter.'
      : `${clear} of ${judged} sounds were clear. ${toWorkOn === 0 ? 'Keep it up.' : `${toWorkOn} ${toWorkOn === 1 ? 'sound' : 'sounds'} to work on.`}`;
  return { clear, judged, toWorkOn, headline, lead };
}

const SEVERITY_RANK: Record<FeedbackTip['severity'], number> = { major: 0, minor: 1, info: 2 };

/** Tips sorted major first, keeping the server order within a severity. */
export function sortTips(tips: FeedbackTip[]): FeedbackTip[] {
  return tips
    .map((t, i) => ({ t, i }))
    .sort((a, b) => SEVERITY_RANK[a.t.severity] - SEVERITY_RANK[b.t.severity] || a.i - b.i)
    .map((x) => x.t);
}

/** The word to open first: the first with a confident problem, else the first word. */
export function firstWordToOpen(r: ScoringResult): number {
  const i = r.words.findIndex((w) => needsWork(wordVerdict(w)));
  return i >= 0 ? i : 0;
}
