import { render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import type { CourseDetail, CourseSummary, PracticeWord } from './api';
import { continueCourse, isNewLearner, lessonNumber, orderCourses } from './api';
import { humaniseId, lessonTitle } from './courseText';
import { pathStates } from './CourseDetailPage';
import { LessonComplete } from './LessonComplete';
import { LessonProgress } from './LessonProgress';
import { clamp01, lessonFraction, lessonStep, percent, settleFrames, tweenAt } from './progressMath';
import { daysSince, soundName, wordReason } from './wordReason';

const NOW = Date.parse('2026-11-29T12:00:00Z');
const word = (over: Partial<PracticeWord>): PracticeWord => ({
  word: 'right',
  item_id: 'i',
  content_id: 'c',
  kind: 'word',
  weakness_0_1: 0.7,
  reason: 'weak_phones',
  reasons: ['weak_phones'],
  last_practiced_at: null,
  weak_phones: ['R'],
  attempts: 3,
  ...over,
});

describe('progress maths', () => {
  it('counts answered items, plus the one just scored, and clamps', () => {
    expect(lessonFraction(3, 8)).toBe(0.375);
    expect(lessonFraction(3, 8, true)).toBe(0.5);
    expect(lessonFraction(9, 8)).toBe(1);
    expect(lessonFraction(2, 0)).toBe(0);
    expect(clamp01(Number.NaN)).toBe(0);
  });

  it('labels the item on screen, 1-based and never past the last', () => {
    expect(lessonStep(0, 8)).toBe(1);
    expect(lessonStep(2, 8)).toBe(3);
    expect(lessonStep(8, 8)).toBe(8);
  });

  it('never shows 0 % once something is done', () => {
    expect(percent(0)).toBe(0);
    expect(percent(0.001)).toBe(1);
    expect(percent(0.5)).toBe(50);
    expect(percent(1.2)).toBe(100);
  });

  it('overshoots by a quarter of the gain (max 4 points), then settles on the target', () => {
    const f = settleFrames(0.33, 0.5);
    expect(f.map((x) => x.offset)).toEqual([0, 0.72, 1]);
    expect(f[0].value).toBe(0.33);
    expect(f[1].value).toBeCloseTo(0.54, 5);
    expect(f[2].value).toBe(0.5);
    expect(settleFrames(0.1, 0.2)[1].value).toBeCloseTo(0.225, 5);
  });

  it('never overshoots past 100 % or moves backward', () => {
    expect(settleFrames(0.8, 1)).toEqual([
      { offset: 0, value: 0.8 },
      { offset: 1, value: 1 },
    ]);
    expect(settleFrames(0.6, 0.4).at(-1)!.value).toBe(0.6);
  });

  it('tweens with an ease-out', () => {
    expect(tweenAt(0, 100, 0, 1000)).toBe(0);
    expect(tweenAt(0, 100, 500, 1000)).toBe(87.5);
    expect(tweenAt(0, 100, 2000, 1000)).toBe(100);
    expect(tweenAt(0, 100, 10, 0)).toBe(100);
  });
});

describe('words to practice: reason text', () => {
  it('names the weak sound in plain letters', () => {
    expect(soundName('R')).toBe('/r/');
    expect(soundName('TH')).toBe('/th/');
    expect(soundName('IY1')).toBe('/ee/');
    expect(wordReason(word({ reason: 'weak_phones', weak_phones: ['R'] }), NOW)).toBe('The /r/ sound');
    expect(wordReason(word({ reason: 'weak_phones', weak_phones: [] }), NOW)).toBe('Its sounds need some work');
  });

  it('words misses, time since practice, first language and new words', () => {
    expect(wordReason(word({ reason: 'recent_misses' }), NOW)).toBe('Tricky in your last few tries');
    expect(wordReason(word({ reason: 'not_practiced_lately', last_practiced_at: '2026-11-26T09:00:00Z' }), NOW)).toBe('Last practiced 3 days ago');
    expect(wordReason(word({ reason: 'not_practiced_lately', last_practiced_at: '2026-11-28T09:00:00Z' }), NOW)).toBe('Last practiced yesterday');
    expect(wordReason(word({ reason: 'not_practiced_lately', last_practiced_at: '2026-11-15T09:00:00Z' }), NOW)).toBe('Not practiced this week');
    expect(wordReason(word({ reason: 'not_practiced_lately', last_practiced_at: null }), NOW)).toBe('Not practiced lately');
    expect(wordReason(word({ reason: 'l1_pattern', weak_phones: ['L'] }), NOW)).toBe('The /l/ sound, often tricky from your first language');
    expect(wordReason(word({ reason: 'new_word', weak_phones: ['TH'] }), NOW)).toBe('New for you · the /th/ sound');
    expect(daysSince('2026-11-29T11:00:00Z', NOW)).toBe(0);
  });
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
  recommended: false,
  estimated_minutes: 30,
  ...over,
});

describe('courses', () => {
  it('orders recommended, then For you, then the rest', () => {
    const list = [course({ id: 'a' }), course({ id: 'for-you', kind: 'generated' }), course({ id: 'b', recommended: true })];
    expect(orderCourses(list).map((c) => c.id)).toEqual(['b', 'for-you', 'a']);
  });

  it('tells new learners from returning ones and picks the course to continue', () => {
    expect(isNewLearner([course({}), course({ id: 'x' })])).toBe(true);
    const list = [course({ lessons_completed: 2, progress_0_1: 0.33, next_lesson_id: 'r-and-l-3' }), course({ id: 'for-you', recommended: true, lessons_completed: 1, progress_0_1: 0.2, next_lesson_id: 'for-you-2' })];
    expect(isNewLearner(list)).toBe(false);
    expect(continueCourse(list)?.id).toBe('for-you');
    expect(continueCourse([course({ recommended: true })])?.id).toBe('r-and-l');
    expect(lessonNumber('for-you-12')).toBe(12);
  });

  it('falls back to a readable name when a course key is missing', () => {
    expect(humaniseId('r-and-l')).toBe('R and L');
    expect(humaniseId('th-sounds')).toBe('TH sounds');
    expect(lessonTitle({ title_key: 'course.nope.l9.title', order: 9 })).toBe('Lesson 9');
    expect(lessonTitle({ title_key: 'course.r_and_l.l1.title', order: 1 })).toBe('Hear R and L');
  });

  it('lays out the path: done, current, the next one, then locked', () => {
    const l = (n: number, status: CourseDetail['lessons'][number]['status']) => ({ id: `c-${n}`, status }) as CourseDetail['lessons'][number];
    const states = pathStates({ next_lesson_id: 'c-3', lessons: [l(1, 'completed'), l(2, 'completed'), l(3, 'available'), l(4, 'locked'), l(5, 'locked')] });
    expect(states).toEqual(['completed', 'completed', 'current', 'upcoming', 'locked']);
    expect(pathStates({ next_lesson_id: 'c-2', lessons: [l(1, 'completed'), l(2, 'in_progress')] })).toEqual(['completed', 'current']);
  });
});

describe('LessonProgress', () => {
  it('shows "3 of 8" and a labelled bar of answered items', () => {
    render(<LessonProgress stepsDone={2} step={3} itemCount={8} title="R and L · Lesson 2" />);
    expect(screen.getByTestId('lesson-progress')).toHaveTextContent('3 of 8');
    const bar = screen.getByRole('progressbar', { name: 'Lesson progress' });
    expect(bar).toHaveAttribute('aria-valuenow', '25');
    expect(bar).toHaveAttribute('aria-valuetext', '2 of 8 done');
  });
});

describe('LessonComplete', () => {
  it('says the lesson is complete, the new course progress and offers the next lesson', () => {
    const onNext = vi.fn();
    render(
      <MemoryRouter>
        <LessonComplete
          outcome={{ lesson_id: 'r-and-l-3', course_id: 'r-and-l', completed: true, score_0_100: 77, course_progress_before_0_1: 0.333, course_progress_after_0_1: 0.5, next_lesson_id: 'r-and-l-4' }}
          streak={{ before_days: 2, after_days: 3, increased: true }}
          courseName="R and L"
          lessonIndex={3}
          onNext={onNext}
          nextBusy={false}
          onToday={() => undefined}
          onDetails={() => undefined}
        />
      </MemoryRouter>,
    );
    const dialog = screen.getByRole('dialog', { name: 'Lesson complete' });
    expect(screen.getByRole('heading', { level: 1 })).toHaveFocus();
    expect(dialog).toHaveTextContent('You moved R and L to 50%. Average score 77.');
    expect(within(dialog).getByRole('progressbar')).toHaveAttribute('aria-valuetext', 'From 33% to 50%');
    expect(dialog).toHaveTextContent('days in a row');
    within(dialog).getByRole('button', { name: /Next lesson/ }).click();
    expect(onNext).toHaveBeenCalled();
  });
});
