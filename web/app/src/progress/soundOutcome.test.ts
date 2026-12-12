import { describe, expect, it } from 'vitest';
import type { SkillProgress } from '../api/types';
import { soundOutcome } from './soundOutcome';

const now = Date.parse('2026-11-29T12:00:00Z');
const s = (over: Partial<SkillProgress>): SkillProgress => ({
  skill_id: 'phone:R',
  display_name: 'R',
  p_mastery: 0.6,
  uncertainty: 0.1,
  trend: 'improving',
  attempts: 10,
  last_practiced_at: null,
  stability_days: 3,
  due_at: null,
  ...over,
});

describe('soundOutcome', () => {
  it('waits for enough takes before counting', () => {
    expect(soundOutcome([], now).measuring).toBe(true);
    expect(soundOutcome([s({ attempts: 5 })], now).measuring).toBe(true);
    expect(soundOutcome([s({ attempts: 12 })], now).measuring).toBe(false);
  });

  it('does not count sounds that are still being measured', () => {
    const o = soundOutcome([s({ attempts: 20 }), s({ skill_id: 'phone:L', uncertainty: 0.4, trend: 'improving' })], now);
    expect(o.improving).toBe(1);
  });

  it('counts improving, strong and declining from trend and mastery', () => {
    const o = soundOutcome(
      [s({}), s({ skill_id: 'phone:L', p_mastery: 0.85, trend: 'stable' }), s({ skill_id: 'phone:TH', p_mastery: 0.3, trend: 'declining' }), s({ skill_id: 'phone:V', p_mastery: null, attempts: 0 })],
      now,
    );
    expect(o).toEqual({ measuring: false, improving: 1, strong: 1, declining: 1 });
  });
});
