import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it } from 'vitest';
import type { CourseSummary } from '../courses/api';
import type { ProgressSummary } from '../api/types';
import { todayLayout, TodayView, weekDays, type TodayData } from './Today';

afterEach(() => localStorage.clear());

const summary = (over: Partial<ProgressSummary> = {}): ProgressSummary => ({
  attempts_total: 0,
  attempts_last_7_days: 0,
  average_overall_0_100: null,
  streak_days: 0,
  focus_skills: [],
  is_stub: false,
  streak: { current_days: 0, best_days: 0, practiced_today: false, timezone: 'UTC' },
  minutes_last_7_days: 0,
  due_reviews: 0,
  placement_done: false,
  active_session_id: null,
  ...over,
});
const course = (over: Partial<CourseSummary>): CourseSummary => ({
  id: 'r-and-l',
  title_key: 'course.r_and_l.title',
  description_key: 'course.r_and_l.description',
  kind: 'authored',
  skills: [],
  lesson_count: 6,
  lessons_completed: 0,
  next_lesson_id: 'r-and-l-1',
  progress_0_1: 0,
  locked: false,
  recommended: true,
  estimated_minutes: 30,
  status: 'not_started',
  last_activity_at: null,
  ...over,
});
const forYou = (over: Partial<CourseSummary> = {}) =>
  course({ id: 'for-you', kind: 'generated', title_key: 'course.for_you.title', description_key: 'course.for_you.description', recommended: false, lesson_count: 5, next_lesson_id: 'for-you-1', ...over });

function view(data: TodayData) {
  return render(
    <MemoryRouter>
      <TodayView data={data} onStartSession={() => undefined} starting={false} onStartLesson={() => undefined} lessonBusy={null} />
    </MemoryRouter>,
  );
}
const primaries = () => [...document.querySelectorAll('.btn.primary')].map((e) => e.textContent);

describe('Today', () => {
  it('chooses the layout from course history', () => {
    expect(todayLayout(null)).toBe('new');
    expect(todayLayout([course({}), forYou()])).toBe('new');
    expect(todayLayout([course({ lessons_completed: 1 }), forYou()])).toBe('returning');
  });

  it('new learner, no placement: welcome, stats, placement as the one primary, lessons one tap away, how a lesson works, streak at 0', () => {
    view({ summary: summary(), courses: [course({}), forYou()], words: [], activity: null });
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Welcome to Clearspeak');
    expect(screen.getByRole('heading', { name: 'Find your focus sounds' })).toBeInTheDocument();
    expect(primaries()).toEqual(['Start the 3-minute check']);
    expect(screen.getByRole('button', { name: /^Or start R\sand\sL, lesson 1$/ })).not.toHaveClass('btn');
    expect(screen.queryByRole('button', { name: 'Skip, start a session' })).toBeNull();
    const stats = screen.getByLabelText('Your stats');
    expect(stats).toHaveTextContent('Day streak');
    expect(stats).toHaveTextContent('Lessons done0');
    expect(screen.getByRole('heading', { name: 'Lessons for you' })).toBeInTheDocument();
    // The first course is the hero's text link; every other open course gets its own start button.
    expect(screen.getAllByTestId('home-lesson')).toHaveLength(1);
    expect(screen.getByTestId('home-lesson')).toHaveTextContent('Start lesson 1');
    expect(screen.getByRole('heading', { name: 'How a lesson works' })).toBeInTheDocument();
    expect(screen.getByText('Your streak starts today.')).toBeInTheDocument();
  });

  it('new learner after placement: the first lesson is the primary action', () => {
    view({ summary: summary({ placement_done: true }), courses: [course({}), forYou()], words: [], activity: null });
    expect(primaries()).toEqual(['Start lesson 1']);
    expect(screen.getByRole('button', { name: "Start today's session (10 min)" })).toBeInTheDocument();
  });

  it('returning learner: continue the course, streak with the week, words to practice, reviews due', () => {
    const today = new Date().toISOString().slice(0, 10);
    view({
      summary: summary({ placement_done: true, due_reviews: 2, minutes_last_7_days: 21, streak: { current_days: 2, best_days: 9, practiced_today: true, timezone: 'UTC' } }),
      courses: [
        course({ recommended: false, lessons_completed: 2, progress_0_1: 0.33, next_lesson_id: 'r-and-l-3', status: 'in_progress', last_activity_at: '2026-11-29T10:00:00Z' }),
        forYou({ recommended: true, lessons_completed: 1, progress_0_1: 0.2, next_lesson_id: 'for-you-2', status: 'in_progress', last_activity_at: '2026-11-28T08:00:00Z' }),
      ],
      words: [{ word: 'right', item_id: 'w1', content_id: 'c', kind: 'word', weakness_0_1: 0.7, reason: 'recent_misses', reasons: [], last_practiced_at: null, weak_phones: ['R'], attempts: 3 }],
      activity: { days: [{ date: today, attempts: 4, minutes: 3 }], streak: { current_days: 2, best_days: 9, practiced_today: true, timezone: 'UTC' } },
    });
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Today');
    expect(screen.getByText('Continue your course')).toBeInTheDocument();
    expect(primaries()).toEqual(['Continue with lesson 3']);
    expect(screen.getByRole('heading', { name: /^R\sand\sL$/ })).toBeInTheDocument();
    expect(screen.getByTestId('recommended-next')).toHaveTextContent('Recommended next');
    expect(screen.getByTestId('recommended-next')).toHaveTextContent('For you');
    expect(screen.getByTestId('recommended-next')).toHaveTextContent('Continue with lesson 2');
    const stats = screen.getByLabelText('Your stats');
    expect(stats).toHaveTextContent('Lessons done3');
    expect(stats).toHaveTextContent('Best: 9 days');
    expect(stats).toHaveTextContent('Minutes this week21');
    expect(screen.getByText(/2-day streak/)).toBeInTheDocument();
    expect(screen.getByText(/You practiced on 1 of the last 7 days · 21 min/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Words to practice' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /right/ })).toHaveAttribute('href', '/practice/w1');
    expect(screen.getByText('2 sounds are due for a quick review.')).toBeInTheDocument();
  });

  it('counts practiced days in the last week', () => {
    const now = new Date('2026-11-29T12:00:00Z');
    const days = weekDays({ days: [{ date: '2026-11-29', attempts: 2, minutes: 1 }, { date: '2026-11-20', attempts: 2, minutes: 1 }] }, now, 'UTC');
    expect(days).toHaveLength(7);
    expect(days.filter((d) => d.practiced).map((d) => d.date)).toEqual(['2026-11-29']);
  });
});
