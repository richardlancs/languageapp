import { render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api/client';
import { SessionSummaryPage, stoppedEarly, SummaryView } from './SessionSummaryPage';

const { get, end } = vi.hoisted(() => ({ get: vi.fn(), end: vi.fn() }));
vi.mock('./api', async (orig) => ({
  ...(await orig<typeof import('./api')>()),
  sessionApi: { get, end },
  progressApi: { summary: () => Promise.reject(new Error('no')) },
}));

const SUMMARY = {
  session_id: 's',
  kind: 'practice' as const,
  items_completed: 5,
  duration_s: 200,
  average_overall_0_100: 70,
  skills_practiced: ['contrast:L-R'],
  mastery_changes: [{ skill_id: 'contrast:L-R', p_before: 0.3, p_after: 0.4 }],
};
const SESSION = { status: 'completed' as const, target_items: 20, time_budget_s: 600 };

describe('stoppedEarly', () => {
  it('is true before the item target and before time is up', () => {
    expect(stoppedEarly(SUMMARY, SESSION)).toBe(true);
    expect(stoppedEarly({ ...SUMMARY, items_completed: 20 }, SESSION)).toBe(false);
    expect(stoppedEarly({ ...SUMMARY, duration_s: 601 }, SESSION)).toBe(false);
    expect(stoppedEarly(SUMMARY, { ...SESSION, status: 'abandoned' })).toBe(true);
    expect(stoppedEarly(SUMMARY, null)).toBe(false);
  });
  it('follows the lesson outcome for lessons', () => {
    const lesson = { lesson_id: 'l', course_id: 'c', completed: false, score_0_100: 50, course_progress_before_0_1: 0, course_progress_after_0_1: 0, next_lesson_id: null, next_course_id: null };
    expect(stoppedEarly({ ...SUMMARY, lesson }, SESSION)).toBe(true);
    expect(stoppedEarly({ ...SUMMARY, lesson: { ...lesson, completed: true } }, SESSION)).toBe(false);
  });
});

describe('early summary', () => {
  it('says "You stopped early" with no gain or praise claims', () => {
    render(
      <MemoryRouter>
        <SummaryView summary={SUMMARY} streak={null} early />
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('You stopped early');
    expect(screen.getByText(/You made 5 recordings before stopping/)).toBeInTheDocument();
    expect(screen.queryByText(/stronger/)).toBeNull();
    expect(screen.queryByText(/complete/i)).toBeNull();
  });
});

describe('SessionSummaryPage', () => {
  beforeEach(() => {
    get.mockReset();
    end.mockReset();
  });
  const at = (id: string) =>
    render(
      <MemoryRouter initialEntries={[`/session/${id}/summary`]}>
        <Routes>
          <Route path="/session/:sessionId/summary" element={<SessionSummaryPage />} />
          <Route path="/session/:sessionId" element={<p>the session</p>} />
        </Routes>
      </MemoryRouter>,
    );

  it('shows not found and never POSTs end for an unknown id', async () => {
    get.mockRejectedValue(new ApiError(404, 'not_found', null));
    at('11111111-1111-4111-8111-111111111111');
    expect(await screen.findByRole('heading', { name: "This session doesn't exist" })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to Today' })).toHaveAttribute('href', '/today');
    expect(end).not.toHaveBeenCalled();
  });

  it('treats a malformed id as not found, not as a retryable error', async () => {
    get.mockRejectedValue(new ApiError(400, 'bad_request', null));
    at('nope');
    expect(await screen.findByRole('heading', { name: "This session doesn't exist" })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /try again/i })).toBeNull();
    expect(end).not.toHaveBeenCalled();
  });

  it('goes back to a session that is still active instead of ending it', async () => {
    get.mockResolvedValue({ ...SESSION, status: 'active' });
    at('22222222-2222-4222-8222-222222222222');
    expect(await screen.findByText('the session')).toBeInTheDocument();
    expect(end).not.toHaveBeenCalled();
  });

  it('shows the stopped-early summary for an ended session', async () => {
    get.mockResolvedValue(SESSION);
    end.mockResolvedValue(SUMMARY);
    at('33333333-3333-4333-8333-333333333333');
    expect(await screen.findByRole('heading', { level: 1, name: 'You stopped early' })).toBeInTheDocument();
  });
});
