import type { ScoringResult } from '../api/types';
import { phoneVerdict, type Verdict } from './verdict';

/**
 * The learner's previous take on the same item, so Results can roll the score from the old
 * number and flash the sounds that changed (P5-UX-6). Kept in sessionStorage only: it is a
 * moment-to-moment comparison, not history.
 */
export interface TakeSnapshot {
  score: number;
  verdicts: Verdict[][];
}

interface Entry extends TakeSnapshot {
  attemptId: string;
  prev: TakeSnapshot | null;
}

const KEY = 'cs.prevTake';

function readAll(): Record<string, Entry> {
  try {
    return JSON.parse(sessionStorage.getItem(KEY) ?? '{}') as Record<string, Entry>;
  } catch {
    return {};
  }
}

export function snapshot(result: ScoringResult): TakeSnapshot {
  return { score: result.overall_0_100, verdicts: result.words.map((w) => w.phones.map((p) => phoneVerdict(p))) };
}

/**
 * Records this attempt and returns the take before it on the same item, or null for a first
 * take. Re-opening the same attempt returns the same comparison.
 */
export function rememberTake(itemId: string, attemptId: string, result: ScoringResult): TakeSnapshot | null {
  const all = readAll();
  const entry = all[itemId];
  const prev = entry ? (entry.attemptId === attemptId ? entry.prev : { score: entry.score, verdicts: entry.verdicts }) : null;
  all[itemId] = { attemptId, ...snapshot(result), prev };
  try {
    sessionStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // storage full or blocked: the comparison is a nicety
  }
  return prev;
}

const RANK: Record<Verdict, number> = { good: 3, close: 2, miss: 1, missing: 1, unsure: 0 };

/** 'better' | 'worse' when a known verdict moved, else null (unsure on either side counts as no change). */
export function change(prev: Verdict | undefined, now: Verdict): 'better' | 'worse' | null {
  if (!prev || prev === now || prev === 'unsure' || now === 'unsure') return null;
  return RANK[now] > RANK[prev] ? 'better' : RANK[now] < RANK[prev] ? 'worse' : null;
}
