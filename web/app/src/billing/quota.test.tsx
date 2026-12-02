import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';
import { ApiError } from '../api/client';
import type { Problem } from '../api/types';
import { formatDate } from '../i18n/i18n';
import { weekStartLabel } from '../reports/ReportsPage';
import { nothingSaved, SummaryView } from '../session/SessionSummaryPage';
import { ErrorNotice } from '../components/ui';
import { QuotaWall, quotaOf, type QuotaDetail } from './QuotaWall';

const QUOTA: QuotaDetail = { kind: 'attempts', used: 30, limit: 30, resets_at: '2026-12-03T00:00:00Z' };

describe('quota wall', () => {
  it('words the limit and shows the reset as a local time, never the server string', () => {
    render(
      <MemoryRouter>
        <QuotaWall quota={QUOTA} />
      </MemoryRouter>,
    );
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent("You've used all 30 free recordings for today.");
    expect(alert).toHaveTextContent(formatDate(QUOTA.resets_at, { timeStyle: 'short' }));
    expect(alert.textContent).not.toMatch(/2026-12-03T/);
    expect(screen.getByRole('link', { name: /plans/i })).toHaveAttribute('href', '/pricing');
  });

  it('falls back to generic copy without quota data', () => {
    render(
      <MemoryRouter>
        <QuotaWall quota={null} />
      </MemoryRouter>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Your free recordings come back tomorrow.');
  });

  it('reads the quota off an ApiError problem', () => {
    const problem = { code: 'quota_exceeded', status: 402, quota: QUOTA, errors: [] } as unknown as Problem;
    expect(quotaOf(new ApiError(402, 'quota_exceeded', problem))).toEqual(QUOTA);
    expect(quotaOf(new ApiError(500, 'internal', null))).toBeNull();
    expect(quotaOf(new Error('x'))).toBeNull();
  });
});

describe('ErrorNotice with quota_exceeded', () => {
  it('shows the localised wall and never the server detail', () => {
    render(
      <MemoryRouter>
        <ErrorNotice code="quota_exceeded" detail="Daily limit reached (server English)" quota={QUOTA} />
      </MemoryRouter>,
    );
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent("You've used all 30 free recordings for today.");
    expect(alert.textContent).not.toMatch(/server English/);
    expect(screen.getByRole('link', { name: /plans/i })).toHaveAttribute('href', '/pricing');
  });
});

describe('report week label', () => {
  it('uses the calendar date in the report zone, not the browser zone', () => {
    // Monday 23 Nov in a UTC+9 account and in a UTC-5 account.
    expect(weekStartLabel('2026-11-23T00:00:00+09:00')).toBe(formatDate(Date.UTC(2026, 10, 23), { dateStyle: 'medium', timeZone: 'UTC' }));
    expect(weekStartLabel('2026-11-23T00:00:00-05:00')).toBe(weekStartLabel('2026-11-23T05:00:00+00:00'));
    expect(weekStartLabel('2026-11-23T00:00:00Z')).toMatch(/23/);
  });
});

describe('lesson with nothing saved', () => {
  const base = { session_id: 's', kind: 'practice' as const, items_completed: 6, duration_s: 90, average_overall_0_100: 0, skills_practiced: [], mastery_changes: [] };
  const lesson = { lesson_id: 'l1', course_id: 'c', completed: false, score_0_100: 0, course_progress_before_0_1: 0, course_progress_after_0_1: 0, next_lesson_id: 'l1', next_course_id: null };

  it('is detected only for an unfinished lesson with no real score', () => {
    expect(nothingSaved({ ...base, lesson })).toBe(true);
    expect(nothingSaved({ ...base, lesson: { ...lesson, score_0_100: null } })).toBe(true);
    expect(nothingSaved({ ...base, lesson: { ...lesson, score_0_100: 55 } })).toBe(false);
    expect(nothingSaved({ ...base, lesson: { ...lesson, completed: true, score_0_100: 55 } })).toBe(false);
    expect(nothingSaved(base)).toBe(false);
  });

  it('says nothing was saved and offers to try again', () => {
    let retried = 0;
    render(
      <MemoryRouter>
        <SummaryView summary={{ ...base, lesson }} streak={null} onRetryLesson={() => retried++} />
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Nothing was saved this time');
    screen.getByRole('button', { name: 'Try this lesson again' }).click();
    expect(retried).toBe(1);
    expect(screen.queryByText('Session complete. Nice work!')).toBeNull();
  });
});
