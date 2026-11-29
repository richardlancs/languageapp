import { config } from '../config';
import type { FeedbackTip, PhoneScore, ScoringResult, WordScore } from '../api/types';
import { t } from '../i18n/i18n';
import type { IconName } from '../components/Icon';

/**
 * good: clear · close: almost (distortion) · miss: different or extra sound · missing: not heard
 * unsure: confidence below the threshold, so no verdict is shown.
 */
export type Verdict = 'good' | 'close' | 'miss' | 'missing' | 'unsure';

export interface VerdictMeta {
  icon: IconName;
  /** Legend and screen-reader label (follows the UI language). */
  readonly label: string;
}

export const VERDICT_META: Record<Verdict, VerdictMeta> = {
  good: { icon: 'check', get label() { return t('verdict.good'); } },
  close: { icon: 'approx', get label() { return t('verdict.close'); } },
  miss: { icon: 'cross', get label() { return t('verdict.miss'); } },
  missing: { icon: 'dash', get label() { return t('verdict.missing'); } },
  unsure: { icon: 'question', get label() { return t('verdict.unsure'); } },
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
  if (v === 'miss' && p.error === 'substitution' && p.recognized) return t('verdict.said', { phone: p.recognized });
  if (v === 'miss' && p.error === 'insertion') return t('verdict.extra');
  if (v === 'unsure') return t('verdict.unsureShort');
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
      ? t('results.headline.none')
      : toWorkOn === 0
        ? t('results.headline.all')
        : ratio >= 0.5
          ? t('results.headline.most')
          : t('results.headline.some');
  const lead =
    judged === 0
      ? t('results.lead.none')
      : t('results.lead.counts', { clear, judged, toWorkOn });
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
