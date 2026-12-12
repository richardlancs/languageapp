import type { SkillProgress } from '../api/types';
import { masteryStatus } from './mastery';

/** Fewer scored takes than this across all sounds and Today says "keep going" instead of counting. */
export const MIN_TAKES_FOR_OUTCOME = 12;

export interface SoundOutcome {
  /** Not enough evidence yet to say how sounds are changing. */
  measuring: boolean;
  improving: number;
  strong: number;
  declining: number;
}

/**
 * How the learner's sounds are changing, from the engine's own per-sound trend and mastery
 * (each built from many takes). Never a single average score: one take is weak evidence.
 */
export function soundOutcome(skills: SkillProgress[], now: number): SoundOutcome {
  const measured = skills.filter((s) => s.p_mastery !== null && s.attempts > 0);
  const takes = measured.reduce((n, s) => n + s.attempts, 0);
  const settled = measured.filter((s) => masteryStatus(s, now) !== 'measuring');
  return {
    measuring: takes < MIN_TAKES_FOR_OUTCOME || settled.length === 0,
    improving: settled.filter((s) => s.trend === 'improving').length,
    strong: settled.filter((s) => masteryStatus(s, now) === 'strong').length,
    declining: settled.filter((s) => s.trend === 'declining').length,
  };
}
