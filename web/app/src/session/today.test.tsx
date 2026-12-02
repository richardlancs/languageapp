import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CourseSummary, PracticeWord } from '../courses/api';
import type { ProgressSummary } from '../api/types';
import { planCourses } from '../courses/api';
import { todayLayout, TodayView, weekDays, type TodayData } from './Today';

// Dates come from a fixed clock and a fixed time zone, never from the machine running the tests.
vi.mock('./api', async (orig) => ({ ...(await orig<typeof import('./api')>()), timezone: () => 'UTC' }));
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date('2026-11-29T12:00:00Z'));
});
afterEach(() => {
  vi.useRealTimers();
  localStorage.clear();
});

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

  it('new learner, no data: the 3-minute check is the one primary; no zero tiles, empty cards or weak sounds; other courses behind "All courses"', () => {
    const words: PracticeWord[] = [{ word: 'right', item_id: 'w1', content_id: 'c', kind: 'word', weakness_0_1: 0.7, reason: 'recent_misses', reasons: [], last_practiced_at: null, weak_phones: ['R'], attempts: 0 }];
    view({ summary: summary({ focus_skills: ['phone:R'] }), courses: [course({}), forYou()], words, activity: null });
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Welcome to Clearspeak');
    expect(screen.getByRole('heading', { name: 'The 3-minute check' })).toBeInTheDocument();
    expect(primaries()).toEqual(['Start the 3-minute check']);
    expect(screen.getByRole('button', { name: /^Or start R\sand\sL, lesson 1$/ })).not.toHaveClass('btn');
    expect(screen.queryByRole('button', { name: 'Skip, start a session' })).toBeNull();
    // Nothing empty: no stat tiles, no week card, no "words picked from your recordings", no weak-sound chips.
    expect(screen.queryByLabelText('Your stats')).toBeNull();
    expect(screen.queryByText('The last 7 days')).toBeNull();
    expect(screen.queryByTestId('words-to-practice')).toBeNull();
    expect(screen.queryByText('Your focus sounds')).toBeNull();
    // The other courses are one link away, not five cards.
    expect(screen.queryAllByTestId('home-lesson')).toHaveLength(0);
    expect(screen.queryByRole('heading', { name: 'Lessons for you' })).toBeNull();
    expect(screen.getByRole('link', { name: 'All courses' })).toHaveAttribute('href', '/courses');
    expect(screen.getByRole('heading', { name: 'How a lesson works' })).toBeInTheDocument();
  });

  it('before placement, Today suggests the same first lesson the Courses page features', () => {
    const list = [course({ recommended: false }), forYou({ recommended: true })];
    view({ summary: summary(), courses: list, words: [], activity: null });
    const primary = planCourses(list).primary!;
    expect(primary.id).toBe('for-you');
    expect(screen.getByRole('button', { name: /^Or start Your words, lesson 1$/ })).toBeInTheDocument();
  });

  it('new learner after placement: the first lesson is the primary action', () => {
    view({ summary: summary({ placement_done: true }), courses: [course({}), forYou()], words: [], activity: null });
    expect(primaries()).toEqual(['Start lesson 1']);
    expect(screen.getByRole('button', { name: "Start today's session (10 min)" })).toBeInTheDocument();
  });

  it('returning learner: continue the course, streak with the week, words to practice, reviews due', () => {
    const today = '2026-11-29';
    view({
      summary: summary({ placement_done: true, attempts_total: 12, due_reviews: 2, minutes_last_7_days: 21, streak: { current_days: 2, best_days: 9, practiced_today: true, timezone: 'UTC' } }),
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
    expect(screen.getByTestId('recommended-next')).toHaveTextContent('Your words');
    expect(screen.getByTestId('recommended-next')).toHaveTextContent('Continue with lesson 2');
    const stats = screen.getByLabelText('Your stats');
    expect(stats).toHaveTextContent('Lessons done3');
    expect(stats).toHaveTextContent('Best: 9 days');
    // The strip names days in words, never as ISO dates, for the eye and for screen readers.
    expect(screen.getByText(/Sunday 29 November \(today\)/)).toBeInTheDocument();
    expect(screen.getByText(/Monday 23 November: no practice/)).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/\d{4}-\d{2}-\d{2}/);
    expect(stats).toHaveTextContent('Minutes this week21');
    expect(screen.getByText(/2-day streak/)).toBeInTheDocument();
    expect(screen.getByText(/You practiced on 1 of the last 7 days · 21 min/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Words to practice' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /right/ })).toHaveAttribute('href', '/practice/w1');
    expect(screen.getByText('2 sounds are due for a quick review.')).toBeInTheDocument();
  });

  it('says "Best: 1 day" in the singular', () => {
    view({
      summary: summary({ attempts_total: 3, streak: { current_days: 1, best_days: 1, practiced_today: true, timezone: 'UTC' } }),
      courses: [course({})],
      words: [],
      activity: null,
    });
    expect(screen.getByLabelText('Your stats')).toHaveTextContent('Best: 1 day');
    expect(screen.getByLabelText('Your stats')).not.toHaveTextContent('1 days');
  });

  it('counts practiced days in the last week', () => {
    const now = new Date('2026-11-29T12:00:00Z');
    const days = weekDays({ days: [{ date: '2026-11-29', attempts: 2, minutes: 1 }, { date: '2026-11-20', attempts: 2, minutes: 1 }] }, now, 'UTC');
    expect(days).toHaveLength(7);
    expect(days.filter((d) => d.practiced).map((d) => d.date)).toEqual(['2026-11-29']);
  });
});
