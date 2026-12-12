import { config } from '../config';
import type { FeedbackTip, PhoneScore, ScoringResult, WordScore } from '../api/types';
import { t } from '../i18n/i18n';
import { phoneIpa } from '../i18n/phones';
import type { IconName } from '../components/Icon';

/**
 * good: clear · close: understandable but accented (level `accented`; old results: distortion) · miss: different or extra sound · missing: not heard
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
  // Phase 5A: the scorer's own three-level verdict wins. "unjudged" is how it says "not sure",
  // so the old confidence cut-off (which hid most real errors) no longer applies.
  if (p.level) {
    switch (p.level) {
      case 'native':
        return 'good';
      case 'accented':
        return 'close';
      case 'unjudged':
        return 'unsure';
      case 'wrong':
        return p.error === 'deletion' ? 'missing' : 'miss';
    }
  }
  // Pre-5A results (level null): keep the old mapping from `error`.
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
  if (v === 'miss' && p.error === 'substitution' && p.recognized) return t('verdict.said', { phone: phoneIpa(p.recognized) });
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

/** A wrong or missing sound (not merely "close"). */
export function isMiss(v: Verdict): boolean {
  return v === 'miss' || v === 'missing';
}

export type RetryKind = 'partial' | 'off_target' | 'no_speech';

/** Set when the recording did not match the sentence: show a retry message instead of a score. */
export function retryKind(r: ScoringResult): RetryKind | null {
  const s = r.utterance_check?.status;
  return s === 'partial' || s === 'off_target' || s === 'no_speech' ? s : null;
}

/**
 * Drill "passed": the sentence was matched and no judged sound is wrong or missing.
 * "Close" sounds do not block a pass (accented but understandable); unsure ones are not counted against.
 */
export function drillPassed(r: ScoringResult): boolean {
  if (retryKind(r)) return false;
  return !r.words.some((w) => w.phones.some((p) => isMiss(phoneVerdict(p))));
}

export interface ResultSummary {
  clear: number;
  judged: number;
  toWorkOn: number;
  /** Phones the scorer did not judge. */
  unsure: number;
  headline: string;
  lead: string;
}

export const GOOD_SCORE = 80;
export const OK_SCORE = 60;

function headlineFor(x: { judged: number; total: number; toWorkOn: number; ratio: number; mostlyJudged: boolean; unsure: number; score: number }): string {
  // Fewer than half of the sounds were judged: say so (the server says the same in its tip).
  if (x.judged === 0 || x.judged * 2 < x.total) return t('results.headline.none');
  if (x.toWorkOn === 0) {
    if (x.score < GOOD_SCORE) return t('results.headline.smooth');
    return x.mostlyJudged ? t('results.headline.all') : t('results.headline.partial', { count: x.unsure });
  }
  // "Most" means more than half: 2 of 4 clear is not "most".
  return x.ratio > 0.5 && x.score >= OK_SCORE ? t('results.headline.most') : t('results.headline.some');
}

/** Lead with what went well (design principle 3). */
export function summarize(r: ScoringResult): ResultSummary {
  let clear = 0;
  let judged = 0;
  let toWorkOn = 0;
  let unsure = 0;
  let total = 0;
  for (const w of r.words) {
    for (const p of w.phones) {
      const v = phoneVerdict(p);
      total++;
      if (v === 'unsure') {
        unsure++;
        continue;
      }
      judged++;
      if (v === 'good') clear++;
      if (needsWork(v)) toWorkOn++;
    }
  }
  const ratio = judged ? clear / judged : 0;
  // "All clear" needs every judged sound good AND at most 10% not judged; otherwise say how many.
  const mostlyJudged = total > 0 && unsure / total <= config.maxUnsureShare;
  // The headline follows the score as well as the sound counts (FIX-007): a low score is never
  // headed "Nice!" or "Great!", and a take where most sounds were not judged is headed as such.
  const score = r.overall_0_100;
  const headline = headlineFor({ judged, total, toWorkOn, ratio, mostlyJudged, unsure, score });
  const lead =
    judged === 0
      ? t('results.lead.none')
      : t('results.lead.counts', { clear, judged, toWorkOn }) + (unsure > 0 ? ` ${t('results.lead.notJudged', { count: unsure })}` : '');
  return { clear, judged, toWorkOn, unsure, headline, lead };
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
