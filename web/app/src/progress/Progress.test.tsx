import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Activity, SkillProgress } from '../api/types';
import { SkillRow, StreakCalendar } from './Progress';

const SKILL: SkillProgress = {
  skill_id: 'contrast:L-R',
  display_name: 'L vs R',
  p_mastery: 0.42,
  uncertainty: 0.1,
  trend: 'improving',
  attempts: 9,
  last_practiced_at: '2026-11-26T08:12:00Z',
  stability_days: 3.5,
  due_at: '2026-11-20T08:00:00Z',
};

describe('SkillRow', () => {
  it('says mastery, range, trend and status in text, and loads the trend on demand', async () => {
    const history = vi.fn().mockResolvedValue({
      skill_id: 'contrast:L-R',
      points: [
        { date: '2026-11-25', p_mastery: 0.35, attempts: 4 },
        { date: '2026-11-26', p_mastery: 0.42, attempts: 5 },
      ],
    });
    render(
      <ul>
        <SkillRow skill={SKILL} now={Date.parse('2026-11-27T12:00:00Z')} loadHistory={history} />
      </ul>,
    );
    const row = screen.getByRole('listitem');
    expect(row).toHaveTextContent('L vs R');
    expect(row).toHaveTextContent('needs review');
    expect(row).toHaveTextContent('About 42% (likely 32–52%)');
    expect(row).toHaveTextContent('improving');
    const btn = screen.getByRole('button', { name: 'Show trend for L vs R' });
    expect(btn).toHaveAttribute('aria-expanded', 'false');
    await userEvent.click(btn);
    expect(history).toHaveBeenCalledWith('contrast:L-R');
    expect(await screen.findByRole('img', { name: /^Mastery over time\. From 35% on Wed 25 Nov to 42% on Thu 26 Nov\.$/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Hide trend for L vs R' })).toHaveAttribute('aria-expanded', 'true');
    const table = screen.getByRole('table');
    expect(within(table).getAllByRole('row')).toHaveLength(3);
  });

  it('has no trend button before there is any evidence', () => {
    render(
      <ul>
        <SkillRow skill={{ ...SKILL, p_mastery: null, uncertainty: null, trend: null, due_at: null }} now={0} loadHistory={vi.fn()} />
      </ul>,
    );
    expect(screen.getByRole('listitem')).toHaveTextContent('not enough data yet');
    expect(screen.queryByRole('button')).toBeNull();
  });
});

describe('StreakCalendar', () => {
  it('lists 28 days with text for each (not colour only)', () => {
    const activity: Activity = {
      days: [
        { date: '2026-11-26', attempts: 20, minutes: 12 },
        { date: '2026-11-27', attempts: 3, minutes: 2 },
      ],
      streak: { current_days: 2, best_days: 9, practised_today: true, timezone: 'UTC' },
    };
    render(<StreakCalendar activity={activity} now={new Date('2026-11-27T12:00:00Z')} tz="UTC" />);
    expect(screen.getByText('days in a row', { exact: false })).toHaveTextContent('2 days in a row · best 9');
    const days = within(screen.getByRole('list', { name: 'Practice in the last 28 days' })).getAllByRole('listitem');
    expect(days).toHaveLength(28);
    expect(days[27]).toHaveTextContent('Fri 27 Nov (today): 3 takes, 2 min');
    expect(days[27].querySelector('svg[data-icon]')).toHaveAttribute('data-icon', 'check');
    expect(days[25]).toHaveTextContent('no practice');
  });
});
