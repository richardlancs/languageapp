import { render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CourseSummary, PracticeWord } from '../courses/api';
import type { ProgressSummary, RecentAttempt, SkillProgress } from '../api/types';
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
  it('chooses the layout from course history, recordings and streak', () => {
    const streak = (best: number) => ({ current_days: best, best_days: best, practiced_today: true, timezone: 'UTC' });
    expect(todayLayout(null, summary())).toBe('new');
    expect(todayLayout([course({}), forYou()], summary())).toBe('new');
    expect(todayLayout([course({ lessons_completed: 1 }), forYou()], summary())).toBe('returning');
    // Just the 3-minute check (its recordings, one day of practice): still new.
    expect(todayLayout([course({})], summary({ placement_done: true, attempts_total: 8, streak: streak(1) }))).toBe('new');
    // Recordings without the check: they have practiced, so not new, even with no lesson finished.
    expect(todayLayout([course({})], summary({ attempts_total: 42 }))).toBe('returning');
    expect(todayLayout(null, summary({ attempts_total: 42 }))).toBe('returning');
    // Practice on more than one day: not new.
    expect(todayLayout([course({})], summary({ placement_done: true, attempts_total: 8, streak: { ...streak(1), best_days: 2 } }))).toBe('returning');
  });

  it('a learner with recordings and a streak but no lesson finished gets the returning page, not the welcome', () => {
    view({
      summary: summary({ attempts_total: 42, minutes_last_7_days: 21, streak: { current_days: 2, best_days: 9, practiced_today: false, timezone: 'UTC' } }),
      courses: [course({}), forYou()],
      words: [],
      activity: null,
    });
    expect(screen.getByRole('heading', { level: 1 })).not.toHaveTextContent('Welcome to Clearspeak');
    expect(screen.queryByTestId('first-steps')).toBeNull();
    // The check is offered once (the side notice), not as a hero card and a checklist step as well.
    expect(screen.queryByRole('heading', { name: 'The 3-minute check' })).toBeNull();
    expect(screen.getAllByRole('link', { name: 'Start the 3-minute check' })).toHaveLength(1);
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
    // "Your first steps": nothing done yet, the check is the next step. The hero card is its one action, so the list has none.
    const steps = within(screen.getByRole('region', { name: 'Your first steps' }));
    // The account is real setup already done, so the list starts with progress; the mic check was skipped.
    expect(steps.getByText('1 of 5 done')).toBeInTheDocument();
    expect(screen.getByTestId('step-account')).toHaveTextContent('(done)');
    expect(screen.getByTestId('step-mic')).toHaveTextContent('(not started)');
    expect(screen.getByTestId('step-check')).toHaveAttribute('aria-current', 'step');
    expect(screen.getByTestId('step-check')).toHaveTextContent('(next step)');
    expect(steps.queryAllByRole('link')).toHaveLength(0);
    expect(screen.getAllByRole('link', { name: 'Start the 3-minute check' })).toHaveLength(1);
    expect(screen.getByTestId('step-lesson')).toHaveTextContent('(not started)');
    expect(screen.getByTestId('step-streak')).toHaveTextContent('0 of 3 days so far.');
    expect(steps.queryAllByRole('button')).toHaveLength(0);
    expect(screen.queryByRole('heading', { name: 'How a lesson works' })).toBeNull();
  });

  it('new learner without courses: the check is the next step, then all courses once it is done', () => {
    const { unmount } = view({ summary: summary(), courses: null, words: null, activity: null });
    expect(screen.getByTestId('step-check')).toHaveAttribute('aria-current', 'step');
    unmount();
    // After the check, a skipped mic check comes next, with its link.
    const second = view({ summary: summary({ placement_done: true }), courses: null, words: null, activity: null });
    expect(screen.getByTestId('step-mic')).toHaveAttribute('aria-current', 'step');
    expect(within(screen.getByTestId('step-mic')).getByRole('link', { name: 'Check now' })).toHaveAttribute('href', '/onboarding/mic');
    second.unmount();
    localStorage.setItem('cs.micChecked', '1');
    view({ summary: summary({ placement_done: true }), courses: null, words: null, activity: null });
    expect(screen.getByTestId('step-lesson')).toHaveAttribute('aria-current', 'step');
    expect(within(screen.getByTestId('step-lesson')).getByRole('link', { name: 'All courses' })).toHaveAttribute('href', '/courses');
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

  it('new learner after placement: first steps count the check and today\'s practice', () => {
    localStorage.setItem('cs.micChecked', '1');
    const onStartLesson = vi.fn();
    render(
      <MemoryRouter>
        <TodayView
          data={{ summary: summary({ placement_done: true, attempts_total: 5, streak: { current_days: 1, best_days: 1, practiced_today: true, timezone: 'UTC' } }), courses: [course({}), forYou()], words: [], activity: null }}
          onStartSession={() => undefined}
          starting={false}
          onStartLesson={onStartLesson}
          lessonBusy={null}
        />
      </MemoryRouter>,
    );
    expect(screen.getByText('3 of 5 done')).toBeInTheDocument();
    expect(screen.getByTestId('step-check')).toHaveTextContent('(done)');
    expect(screen.getByTestId('step-check')).not.toHaveAttribute('aria-current');
    expect(screen.queryByRole('link', { name: 'Take the check' })).toBeNull();
    expect(screen.getByTestId('step-streak')).toHaveTextContent('1 of 3 days so far.');
    const lesson = within(screen.getByTestId('step-lesson'));
    lesson.getByRole('button', { name: /^Start R\sand\sL$/ }).click();
    expect(onStartLesson).toHaveBeenCalledWith('r-and-l-1', expect.objectContaining({ id: 'r-and-l' }));
  });

  it('returning learners do not get the first-steps checklist', () => {
    view({ summary: summary({ placement_done: true, attempts_total: 3 }), courses: [course({ lessons_completed: 1, next_lesson_id: 'r-and-l-2' })], words: [], activity: null });
    expect(screen.queryByTestId('first-steps')).toBeNull();
  });

  const returningCourses = () => [
    course({ recommended: false, lessons_completed: 2, progress_0_1: 0.33, next_lesson_id: 'r-and-l-3', status: 'in_progress', last_activity_at: '2026-11-29T10:00:00Z' }),
    forYou({ recommended: true, lessons_completed: 1, progress_0_1: 0.2, next_lesson_id: 'for-you-2', status: 'in_progress', last_activity_at: '2026-11-28T08:00:00Z' }),
  ];
  const skill = (over: Partial<SkillProgress>): SkillProgress => ({
    skill_id: 'phone:R',
    display_name: 'R',
    p_mastery: 0.6,
    uncertainty: 0.1,
    trend: 'improving',
    attempts: 10,
    last_practiced_at: '2026-11-28T10:00:00Z',
    stability_days: 3,
    due_at: null,
    ...over,
  });

  it('returning learner after the check: the coach session leads, the course in progress is the first row, week and words beside', () => {
    const today = '2026-11-29';
    view({
      summary: summary({ placement_done: true, attempts_total: 12, attempts_last_7_days: 9, minutes_last_7_days: 21, streak: { current_days: 2, best_days: 9, practiced_today: true, timezone: 'UTC' } }),
      courses: returningCourses(),
      words: [{ word: 'right', item_id: 'w1', content_id: 'c', kind: 'word', weakness_0_1: 0.7, reason: 'recent_misses', reasons: [], last_practiced_at: null, weak_phones: ['R'], attempts: 3 }],
      activity: { days: [{ date: today, attempts: 4, minutes: 3 }], streak: { current_days: 2, best_days: 9, practiced_today: true, timezone: 'UTC' } },
    });
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Today');
    expect(primaries()).toEqual(["Start today's session (10 min)"]);
    expect(screen.getByTestId('today-session')).toHaveTextContent('Recommended for today');
    // The course in progress is one tap away, first in the list, with the only bordered row button.
    const rows = screen.getAllByRole('listitem').filter((li) => li.dataset.testid && /course|recommended|home-lesson/.test(li.dataset.testid));
    expect(rows[0]).toHaveAttribute('data-testid', 'continue-course');
    expect(rows[0]).toHaveTextContent('Continue your course');
    expect(within(rows[0]).getByRole('button', { name: 'Continue with lesson 3' })).toHaveClass('btn', 'small');
    expect(within(rows[0]).getByRole('button', { name: 'Continue with lesson 3' })).not.toHaveClass('quiet');
    expect(screen.getByTestId('recommended-next')).toHaveTextContent('Your words');
    expect(within(screen.getByTestId('recommended-next')).getByRole('button')).toHaveClass('quiet');
    // No effort tiles; the streak shows once, inside the week card.
    expect(screen.queryByLabelText('Your stats')).toBeNull();
    expect(screen.getAllByText(/2-day streak/)).toHaveLength(1);
    const week = within(screen.getByTestId('week-card'));
    expect(week.getByRole('heading', { name: 'This week' })).toBeInTheDocument();
    expect(week.getByText(/You practiced on 1 of the last 7 days · 21 min · 9 recordings/)).toBeInTheDocument();
    // The strip names days in words, never as ISO dates, for the eye and for screen readers.
    expect(screen.getByText(/Sunday 29 November \(today\)/)).toBeInTheDocument();
    expect(screen.getByText(/Monday 23 November: no practice/)).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/\d{4}-\d{2}-\d{2}/);
    expect(screen.getByRole('heading', { name: 'Words to practice' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /right/ })).toHaveAttribute('href', '/practice/w1');
  });

  it('returning learner before the check: the course still leads (the coach has no focus sounds yet)', () => {
    view({ summary: summary({ attempts_total: 42 }), courses: returningCourses(), words: [], activity: null });
    expect(primaries()).toEqual(['Continue with lesson 3']);
    expect(screen.queryByTestId('continue-course')).toBeNull();
    expect(screen.queryByTestId('focus-sounds')).toBeNull();
  });

  it('due reviews get their own button that starts a review', () => {
    const onStartReview = vi.fn();
    render(
      <MemoryRouter>
        <TodayView
          data={{ summary: summary({ placement_done: true, attempts_total: 12, due_reviews: 2 }), courses: returningCourses(), words: [], activity: null }}
          onStartSession={() => undefined}
          starting={false}
          onStartLesson={() => undefined}
          lessonBusy={null}
          onStartReview={onStartReview}
        />
      </MemoryRouter>,
    );
    const due = within(screen.getByTestId('due-review'));
    expect(due.getByText('2 sounds are due for a quick review.')).toBeInTheDocument();
    due.getByRole('button', { name: 'Review 2 sounds (about 2 min)' }).click();
    expect(onStartReview).toHaveBeenCalledOnce();
    // Not a primary: the hero stays the one obvious start.
    expect(primaries()).toHaveLength(1);
  });

  it('focus sounds are tiles with a status in words, a trend and a practice for that sound, never a percentage', () => {
    const onPracticeSound = vi.fn();
    render(
      <MemoryRouter>
        <TodayView
          data={{
            summary: summary({ placement_done: true, attempts_total: 30, focus_skills: ['phone:R', 'phone:TH'] }),
            courses: returningCourses(),
            words: [],
            activity: null,
            skills: [skill({}), skill({ skill_id: 'phone:L', trend: 'stable' })],
          }}
          onStartSession={() => undefined}
          starting={false}
          onStartLesson={() => undefined}
          lessonBusy={null}
          onPracticeSound={onPracticeSound}
        />
      </MemoryRouter>,
    );
    const tiles = within(screen.getByTestId('focus-sounds'));
    expect(tiles.getByRole('heading', { name: 'Your focus sounds' })).toBeInTheDocument();
    const r = within(screen.getByTestId('sound-phone:R'));
    expect(r.getByText('getting there')).toBeInTheDocument();
    expect(r.getByText(/improving/)).toBeInTheDocument();
    // A focus sound with no takes yet still gets its tile.
    expect(within(screen.getByTestId('sound-phone:TH')).getByText('not enough data yet')).toBeInTheDocument();
    expect(screen.getByTestId('focus-sounds').textContent).not.toMatch(/%/);
    r.getByRole('button', { name: /^Practice / }).click();
    expect(onPracticeSound).toHaveBeenCalledWith('phone:R');
    expect(tiles.getByRole('link', { name: 'All sounds' })).toHaveAttribute('href', '/progress');
  });

  it('the outcome line counts sounds improving and strong, and says "keep going" until there is enough evidence', () => {
    const base = { courses: returningCourses(), words: [], activity: null };
    const { unmount } = view({ ...base, summary: summary({ placement_done: true, attempts_total: 4 }), skills: [skill({ attempts: 4 })] });
    expect(screen.getByTestId('sound-outcome')).toHaveTextContent('Keep going.');
    unmount();
    view({
      ...base,
      summary: summary({ placement_done: true, attempts_total: 40 }),
      skills: [skill({}), skill({ skill_id: 'phone:L', p_mastery: 0.9, trend: 'stable' }), skill({ skill_id: 'phone:TH', p_mastery: 0.3, trend: 'declining' })],
    });
    const o = screen.getByTestId('sound-outcome');
    expect(o).toHaveTextContent('How your sounds are changing');
    expect(o).toHaveTextContent('1 sound improving');
    expect(o).toHaveTextContent('1 sound strong');
    expect(o).toHaveTextContent('1 sound needs a refresh');
    expect(o.textContent).not.toMatch(/average|\d+%/i);
  });

  it('this week shows the goal, offers one when none is set, and offers nothing when it could not load', async () => {
    const base = { summary: summary({ placement_done: true, attempts_total: 12, streak: { current_days: 2, best_days: 9, practiced_today: true, timezone: 'UTC' } }), courses: returningCourses(), words: [], activity: null };
    const { unmount } = view({ ...base, goal: { kind: 'active_days', skill_id: null, target: 4, progress: 3, met: false } });
    const goal = within(screen.getByTestId('week-goal'));
    expect(goal.getByText('Practice on 4 days this week')).toBeInTheDocument();
    expect(goal.getByText('3 of 4')).toBeInTheDocument();
    expect(goal.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '75');
    unmount();

    const onSetGoal = vi.fn().mockResolvedValue({ kind: 'active_days', skill_id: null, target: 4, progress: 1, met: false });
    const second = render(
      <MemoryRouter>
        <TodayView data={{ ...base, goal: null }} onStartSession={() => undefined} starting={false} onStartLesson={() => undefined} lessonBusy={null} onSetGoal={onSetGoal} />
      </MemoryRouter>,
    );
    within(screen.getByTestId('week-goal-suggest')).getByRole('button', { name: 'Practice 4 days a week' }).click();
    expect(onSetGoal).toHaveBeenCalledOnce();
    expect(await screen.findByText('1 of 4')).toBeInTheDocument();
    second.unmount();

    view({ ...base });
    expect(screen.queryByTestId('week-goal')).toBeNull();
    expect(screen.queryByTestId('week-goal-suggest')).toBeNull();
  });

  it('after a break, the week card offers a fresh start instead of "no streak"', () => {
    view({ summary: summary({ placement_done: true, attempts_total: 12, streak: { current_days: 0, best_days: 5, practiced_today: false, timezone: 'UTC' } }), courses: returningCourses(), words: [], activity: null });
    // 2026-11-29 is a Sunday; on a Monday it says "New week, fresh start".
    expect(within(screen.getByTestId('week-card')).getByText('Fresh start. Practice today to begin a new streak.')).toBeInTheDocument();
    expect(screen.queryByText(/No streak yet/)).toBeNull();
  });

  it('counts practiced days in the last week', () => {
    const now = new Date('2026-11-29T12:00:00Z');
    const days = weekDays({ days: [{ date: '2026-11-29', attempts: 2, minutes: 1 }, { date: '2026-11-20', attempts: 2, minutes: 1 }] }, now, 'UTC');
    expect(days).toHaveLength(7);
    expect(days.filter((d) => d.practiced).map((d) => d.date)).toEqual(['2026-11-29']);
  });
});

describe('Today with the streak hidden', () => {
  it('keeps the week and the goal but drops the streak line', async () => {
    const { writeShowStreak } = await import('../streak/streakPref');
    writeShowStreak(false);
    render(
      <MemoryRouter>
        <TodayView
          data={{
            summary: summary({ placement_done: true, attempts_total: 12, streak: { current_days: 4, best_days: 9, practiced_today: true, timezone: 'UTC' } }),
            courses: [course({ lessons_completed: 1, next_lesson_id: 'r-and-l-2' })],
            words: [],
            activity: null,
            goal: { kind: 'active_days', skill_id: null, target: 4, progress: 2, met: false },
          }}
          onStartSession={() => undefined}
          starting={false}
          onStartLesson={() => undefined}
          lessonBusy={null}
        />
      </MemoryRouter>,
    );
    expect(screen.getByTestId('week-goal')).toBeInTheDocument();
    expect(screen.queryByText(/4-day streak/)).toBeNull();
  });
});

describe('Today: recordings and recent takes', () => {
  const returning = (over: Partial<ProgressSummary> = {}) => summary({ placement_done: true, attempts_total: 20, ...over });
  const lessons = () => [course({ lessons_completed: 1, next_lesson_id: 'r-and-l-2' })];

  it('says when several recent recordings were too noisy, and reports it once', () => {
    const onEvent = vi.fn();
    const { unmount } = render(
      <MemoryRouter>
        <TodayView
          data={{ summary: returning({ recent_recordings: { checked: 5, noisy: 3 } }), courses: lessons(), words: [], activity: null }}
          onStartSession={() => undefined}
          starting={false}
          onStartLesson={() => undefined}
          lessonBusy={null}
          onEvent={onEvent}
        />
      </MemoryRouter>,
    );
    const hint = screen.getByTestId('noisy-hint');
    expect(hint).toHaveTextContent("3 of your last 5 recordings were noisy, so some sounds weren't judged.");
    expect(within(hint).getByRole('link', { name: 'Check your microphone' })).toHaveAttribute('href', '/onboarding/mic');
    expect(onEvent).toHaveBeenCalledWith('noisy_hint_seen', { noisy: 3, checked: 5 });
    unmount();
    // One noisy take, or an older server without the field: no hint.
    view({ summary: returning({ recent_recordings: { checked: 5, noisy: 1 } }), courses: lessons(), words: [], activity: null });
    expect(screen.queryByTestId('noisy-hint')).toBeNull();
  });

  it('lists recent takes with the verdict in words and a link back to each result', () => {
    const take = (over: Partial<RecentAttempt>): RecentAttempt => ({
      attempt_id: 'a1',
      item_id: 'i1',
      text: 'think',
      scored_at: '2026-11-29T10:00:00Z',
      overall_0_100: 80,
      sounds_judged: 4,
      sounds_close: 0,
      sounds_different: 0,
      ...over,
    });
    view({
      summary: returning(),
      courses: lessons(),
      words: [],
      activity: null,
      recent: [take({}), take({ attempt_id: 'a2', text: 'right', sounds_close: 1, sounds_different: 1 }), take({ attempt_id: 'a3', text: 'sing', sounds_judged: 0 })],
    });
    const recent = within(screen.getByTestId('recent-takes'));
    expect(recent.getByRole('heading', { name: 'Your recent takes' })).toBeInTheDocument();
    expect(recent.getByRole('link', { name: 'think' })).toHaveAttribute('href', '/practice/i1/result/a1');
    expect(recent.getByText('All sounds clear')).toBeInTheDocument();
    expect(recent.getByText('2 sounds to work on')).toBeInTheDocument();
    // Withheld sounds are never shown as clear.
    expect(recent.getByText('Too noisy to judge')).toBeInTheDocument();
  });
});
