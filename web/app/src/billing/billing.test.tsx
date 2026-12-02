import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DsarJob, Plan, WeeklyReport } from '../api/types';
import { JobRow } from '../privacy/PrivacyPage';
import { skillName } from '../i18n/skillName';
import { goalText, ReportView } from '../reports/ReportsPage';
import { limitText, navigation, PlanCard, priceFor, safeRedirect } from './Billing';

const PLUS: Plan = {
  id: 'plus',
  name: 'Plus',
  entitlements: { daily_attempts: null, daily_free_speech_s: 3600, daily_conversation_turns: 200, llm_coach: true, weekly_report: true },
  prices: [
    { region: 'default', currency: 'usd', amount_minor: 999, interval: 'month' },
    { region: 'JP', currency: 'jpy', amount_minor: 1200, interval: 'month' },
  ],
};

afterEach(() => vi.restoreAllMocks());

describe('billing', () => {
  it('picks the regional price, else default', () => {
    expect(priceFor(PLUS, 'month', 'JP')?.currency).toBe('jpy');
    expect(priceFor(PLUS, 'month', 'KR')?.currency).toBe('usd');
    expect(priceFor(PLUS, 'year', 'JP')).toBeNull();
  });

  it('words limits, null meaning unlimited', () => {
    expect(limitText(null, 'attempts')).toBe('Unlimited recordings');
    expect(limitText(180, 'seconds')).toBe('3 minutes of free speech a day');
    expect(limitText(10, 'turns')).toBe('10 conversation turns a day');
  });

  it('renders a plan card with the JPY price and features', () => {
    render(<PlanCard plan={PLUS} interval="month" region="JP" action={null} />);
    expect(screen.getByRole('article', { name: 'Plus' })).toHaveTextContent(/1,200 \/ month/);
    expect(screen.getByText('Unlimited recordings')).toBeInTheDocument();
  });

  it('redirects only to http(s) URLs', () => {
    const spy = vi.spyOn(navigation, 'assign').mockImplementation(() => undefined);
    expect(safeRedirect('https://checkout.example.invalid/c/pay/cs_test_a1b2')).toBe(true);
    expect(spy).toHaveBeenCalledWith('https://checkout.example.invalid/c/pay/cs_test_a1b2');
    expect(safeRedirect('javascript:alert(1)')).toBe(false);
    expect(spy).toHaveBeenCalledTimes(1);
  });
});

describe('reports and goals', () => {
  it('labels skills and goals', () => {
    expect(skillName('phone:TH')).toBe('TH (as in think)');
    expect(skillName('contrast:L-R')).toBe('L and R (light / right)');
    expect(goalText({ kind: 'active_days', target: 1, skill_id: null })).toBe('Practice on 1 day this week');
    expect(goalText({ kind: 'practice_minutes', target: 60, skill_id: null })).toBe('Practice 60 minutes this week');
  });

  it('renders a weekly report with its numbers and goal progress', () => {
    const r: WeeklyReport = {
      week: '2026-W48',
      week_start: '2026-11-23T00:00:00Z',
      practice_minutes: 42,
      attempts: 61,
      sessions: 5,
      conversations: 1,
      active_days: 4,
      streak_days: 9,
      improved: [{ skill_id: 'phone:TH', p_start: 0.4, p_end: 0.55, attempts: 12 }],
      focus_next: ['contrast:L-R'],
      intelligibility: [],
      intelligibility_change: 3,
      goal: { kind: 'practice_minutes', skill_id: null, target: 60, progress: 42, met: false },
      next_goal: null,
      narrative: 'You practiced 42 minutes on 4 days.',
      narrative_source: 'template',
      generated_at: '2026-11-30T06:00:00Z',
    };
    render(<ReportView report={r} />);
    expect(screen.getByText('TH (as in think): 40% to 55%')).toBeInTheDocument();
    expect(screen.getByText('4 of 7')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Goal progress' })).toHaveAttribute('aria-valuenow', '70');
  });
});

describe('privacy jobs', () => {
  const job = (over: Partial<DsarJob>): DsarJob => ({
    id: 'j1',
    kind: 'export',
    status: 'ready',
    requested_at: '2026-11-27T10:00:00Z',
    scheduled_for: null,
    completed_at: '2026-11-27T10:03:00Z',
    expires_at: '2026-11-28T10:03:00Z',
    size_bytes: 18_234_567,
    ...over,
  });

  it('a ready export links to the download redirect', () => {
    render(
      <MemoryRouter>
        <ul>
          <JobRow job={job({})} />
        </ul>
      </MemoryRouter>,
    );
    expect(screen.getByRole('link', { name: 'Download' })).toHaveAttribute('href', '/v1/me/dsar/j1/download');
  });

  it('a scheduled deletion can be cancelled', async () => {
    const onCancel = vi.fn();
    render(
      <ul>
        <JobRow job={job({ id: 'd1', kind: 'delete', status: 'scheduled', scheduled_for: '2026-12-04T10:00:00Z' })} onCancel={onCancel} />
      </ul>,
    );
    await userEvent.click(screen.getByRole('button', { name: 'Cancel deletion' }));
    expect(onCancel).toHaveBeenCalledWith('d1');
  });
});
