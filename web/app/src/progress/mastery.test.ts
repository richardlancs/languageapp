import { describe, expect, it } from 'vitest';
import type { SkillProgress } from '../api/types';
import { isoDay, lastDays, masteryBand, masteryStatus, masteryText } from './mastery';

const NOW = Date.parse('2026-11-27T12:00:00Z');
const skill = (p: Partial<SkillProgress>): SkillProgress => ({
  skill_id: 'phone:TH',
  display_name: 'The TH sound',
  p_mastery: 0.42,
  uncertainty: 0.12,
  trend: 'improving',
  attempts: 9,
  last_practiced_at: null,
  stability_days: 3.5,
  due_at: '2026-11-29T08:00:00Z',
  ...p,
});

describe('mastery', () => {
  it('labels status: no data, due, uncertain, strong, getting there, working', () => {
    expect(masteryStatus(skill({ p_mastery: null, uncertainty: null }), NOW)).toBe('no_data');
    expect(masteryStatus(skill({ due_at: '2026-11-27T08:00:00Z' }), NOW)).toBe('due');
    expect(masteryStatus(skill({ uncertainty: 0.3 }), NOW)).toBe('measuring');
    expect(masteryStatus(skill({ p_mastery: 0.85 }), NOW)).toBe('strong');
    expect(masteryStatus(skill({ p_mastery: 0.6 }), NOW)).toBe('getting_there');
    expect(masteryStatus(skill({}), NOW)).toBe('working');
  });

  it('shows the estimate with its likely range, clipped to 0-100 %', () => {
    expect(masteryBand(skill({ p_mastery: 0.05, uncertainty: 0.2 }))).toEqual([0, 0.25]);
    expect(masteryText(skill({}))).toBe('About 42% (likely 30–54%)');
    expect(masteryText(skill({ uncertainty: 0 }))).toBe('About 42%');
    expect(masteryText(skill({ p_mastery: null }))).toBe('No estimate yet');
  });

  it('lists the last n days in the learner time zone', () => {
    const now = new Date('2026-11-27T23:30:00Z');
    expect(isoDay(now, 'Asia/Tokyo')).toBe('2026-11-28');
    const days = lastDays(28, now, 'UTC');
    expect(days).toHaveLength(28);
    expect(days[27]).toBe('2026-11-27');
    expect(days[0]).toBe('2026-10-31');
  });
});
