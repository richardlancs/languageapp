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
    expect(soundName('TH')).toBe('/θ/');
    expect(soundName('IY1')).toBe('/i/');
    expect(wordReason(word({ reason: 'weak_phones', weak_phones: ['R'] }), NOW)).toBe('The /r/ sound');
    expect(wordReason(word({ reason: 'weak_phones', weak_phones: [] }), NOW)).toBe('Its sounds need some work');
  });

  it('adds why now to the sound, and names the sound whenever there is one', () => {
    const nosound = { weak_phones: [] as PracticeWord['weak_phones'] };
    expect(wordReason(word({ reason: 'recent_misses' }), NOW)).toBe('Tricky in your last few recordings · the /r/ sound');
    expect(wordReason(word({ reason: 'recent_misses', ...nosound }), NOW)).toBe('Tricky in your last few recordings');
    expect(wordReason(word({ reason: 'not_practiced_lately', last_practiced_at: '2026-11-26T09:00:00Z', weak_phones: ['F'] }), NOW)).toBe('Last practiced 3 days ago · the /f/ sound');
    expect(wordReason(word({ reason: 'not_practiced_lately', last_practiced_at: '2026-11-28T09:00:00Z', ...nosound }), NOW)).toBe('Last practiced yesterday');
    expect(wordReason(word({ reason: 'not_practiced_lately', last_practiced_at: '2026-11-15T09:00:00Z', ...nosound }), NOW)).toBe('Not practiced this week');
    expect(wordReason(word({ reason: 'not_practiced_lately', last_practiced_at: null, ...nosound }), NOW)).toBe('Not practiced lately');
    // The strongest reason is the sound; the next one says why now.
    expect(wordReason(word({ reason: 'weak_phones', reasons: ['weak_phones', 'recent_misses'] }), NOW)).toBe('Tricky in your last few recordings · the /r/ sound');
    expect(wordReason(word({ reason: 'l1_pattern', weak_phones: ['L'] }), NOW)).toBe('The /l/ sound, often tricky from your first language');
    expect(wordReason(word({ reason: 'new_word', weak_phones: ['TH'] }), NOW)).toBe('New for you · the /θ/ sound');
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
  status: 'not_started',
  last_activity_at: null,
  ...over,
});

describe('courses', () => {
  it('orders recommended, then For you, then the rest', () => {
    const list = [course({ id: 'a' }), course({ id: 'for-you', kind: 'generated' }), course({ id: 'b', recommended: true })];
    expect(orderCourses(list).map((c) => c.id)).toEqual(['b', 'for-you', 'a']);
  });

  it('tells new learners from returning ones and picks the course to continue', () => {
    expect(isNewLearner([course({}), course({ id: 'x' })])).toBe(true);
    const list = [
      course({ lessons_completed: 2, progress_0_1: 0.33, next_lesson_id: 'r-and-l-3', status: 'in_progress', last_activity_at: '2026-11-29T10:00:00Z' }),
      course({ id: 'for-you', recommended: true, lessons_completed: 1, progress_0_1: 0.2, next_lesson_id: 'for-you-2', status: 'in_progress', last_activity_at: '2026-11-28T10:00:00Z' }),
    ];
    expect(isNewLearner(list)).toBe(false);
    // The course worked on last, not the recommended one.
    expect(continueCourse(list)?.id).toBe('r-and-l');
    // Same time: the one further along.
    const tie = list.map((c) => ({ ...c, last_activity_at: '2026-11-29T10:00:00Z' }));
    expect(continueCourse([tie[1], tie[0]])?.id).toBe('r-and-l');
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
          outcome={{ lesson_id: 'r-and-l-3', course_id: 'r-and-l', completed: true, score_0_100: 77, course_progress_before_0_1: 0.333, course_progress_after_0_1: 0.5, next_lesson_id: 'r-and-l-4', next_course_id: null }}
          streak={{ before_days: 2, after_days: 3, increased: true }}
          courseName="R and L"
          lessonIndex={3}
          recordings={7}
          onNext={onNext}
          nextBusy={false}
          onToday={() => undefined}
          onDetails={() => undefined}
        />
      </MemoryRouter>,
    );
    const dialog = screen.getByRole('dialog', { name: 'Lesson complete' });
    expect(screen.getByRole('heading', { level: 1 })).toHaveFocus();
    expect(dialog).toHaveTextContent('You moved R and L to 50%. Average score 77 from 7 recordings.');
    expect(within(dialog).getByRole('progressbar')).toHaveAttribute('aria-valuetext', 'From 33% to 50%');
    expect(dialog).toHaveTextContent('days in a row');
    within(dialog).getByRole('button', { name: /Next lesson/ }).click();
    expect(onNext).toHaveBeenCalled();
  });
});

describe('lesson why line', () => {
  it('names the lesson target for on-target items and calls the rest practice words', async () => {
    const { onLessonTarget, LessonWhy } = await import('../session/parts');
    expect(onLessonTarget({ primary_skill: 'contrast:L-R', skills: [] }, ['phone:L@onset'])).toBe(true);
    expect(onLessonTarget({ primary_skill: 'stress:lexical', skills: ['stress:lexical'] }, ['phone:L@onset'])).toBe(false);
    const { container, rerender } = render(<LessonWhy item={{ primary_skill: 'contrast:L-R', skills: [] }} skills={['phone:L@onset']} />);
    expect(container).toHaveTextContent('This lesson: Initial L (as in light)');
    rerender(<LessonWhy item={{ primary_skill: 'stress:lexical', skills: [] }} skills={['phone:L@onset']} />);
    expect(container).toHaveTextContent('Practice word: One of your words to practice');
    expect(container).not.toHaveTextContent('focus');
  });
});

describe('LessonComplete at the end of a course', () => {
  it('says the course is complete and names the next course on the primary button', () => {
    render(
      <MemoryRouter>
        <LessonComplete
          outcome={{ lesson_id: 'r-and-l-6', course_id: 'r-and-l', completed: true, score_0_100: 80, course_progress_before_0_1: 0.833, course_progress_after_0_1: 1, next_lesson_id: null, next_course_id: 'th-sounds' }}
          streak={null}
          courseName="R and L"
          lessonIndex={6}
          recordings={7}
          onNext={() => undefined}
          nextLabel="Start TH sounds"
          nextBusy={false}
          onToday={() => undefined}
          onDetails={() => undefined}
        />
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Course complete');
    expect(screen.getByRole('button', { name: /Start TH sounds/ })).toHaveClass('primary');
    expect(screen.getByRole('button', { name: 'Back to Today' })).not.toHaveClass('primary');
  });
});

describe('plain words', () => {
  it('names skills for learners and keeps short course names together', async () => {
    const { friendlySkill, keepTogether } = await import('./courseText');
    expect(friendlySkill('phone:L@onset')).toBe('Initial L (as in light)');
    expect(friendlySkill('phone:R@coda')).toBe('Final R (as in car)');
    expect(friendlySkill('contrast:L-R')).toBe('L and R (light / right)');
    expect(friendlySkill('contrast:IY-IH')).toBe('Sounds in sheep / ship');
    expect(friendlySkill('stress:lexical')).toBe('Word stress');
    expect(keepTogether('R and L')).toBe('R and L');
    expect(keepTogether('Final consonants')).toBe('Final consonants');
  });

  it('spells sounds with the letters of the word', async () => {
    const { alignGraphemes } = await import('../results/graphemes');
    expect(alignGraphemes('lemon', ['L', 'EH1', 'M', 'AH0', 'N'])).toEqual(['l', 'e', 'm', 'o', 'n']);
    expect(alignGraphemes('think', ['TH', 'IH1', 'NG', 'K'])).toEqual(['th', 'i', 'n', 'k']);
    expect(alignGraphemes('photograph', ['F', 'OW1', 'T', 'AH0', 'G', 'R', 'AE2', 'F'])).toEqual(['ph', 'o', 't', 'o', 'g', 'r', 'a', 'ph']);
    expect(alignGraphemes('rice', ['R', 'AY1', 'S'])).toEqual(['r', 'i', 'ce']);
    expect(alignGraphemes('xyz', ['B'])).toBeNull();
  });

  it('splits a word reason into the sound chip and why now', async () => {
    const { wordReasonParts } = await import('./wordReason');
    expect(wordReasonParts(word({ reason: 'not_practiced_lately', last_practiced_at: '2026-11-26T09:00:00Z', weak_phones: ['L'] }), NOW)).toEqual({
      sound: '/l/',
      why: 'Last practiced 3 days ago',
    });
  });
});

describe('course plan (shared by Today and Courses)', () => {
  it('continues the course worked on last; in progress needs a finished lesson', async () => {
    const { planCourses } = await import('./api');
    const plan = planCourses([
      course({ id: 'for-you', kind: 'generated', recommended: true, lessons_completed: 1, progress_0_1: 0.2, next_lesson_id: 'for-you-2', last_activity_at: '2026-11-28T10:00:00Z' }),
      course({ id: 'r-and-l', lessons_completed: 2, progress_0_1: 0.33, next_lesson_id: 'r-and-l-3', last_activity_at: '2026-11-29T10:00:00Z' }),
      course({ id: 'th-sounds', lessons_completed: 0, status: 'in_progress', next_lesson_id: 'th-sounds-1', last_activity_at: '2026-11-27T10:00:00Z' }),
      course({ id: 'final-consonants', lessons_completed: 1, progress_0_1: 0.17, next_lesson_id: 'final-consonants-2', last_activity_at: '2026-11-20T10:00:00Z' }),
    ]);
    expect(plan.primary?.id).toBe('r-and-l');
    expect(plan.resuming).toBe(true);
    expect(plan.recommended?.id).toBe('for-you');
    expect(plan.inProgress.map((c) => c.id)).toEqual(['final-consonants']);
    expect(plan.more.map((c) => c.id)).toEqual(['th-sounds']);
    const fresh = planCourses([course({ id: 'r-and-l', recommended: true }), course({ id: 'for-you', kind: 'generated' })]);
    expect(fresh.primary?.id).toBe('r-and-l');
    expect(fresh.resuming).toBe(false);
    expect(fresh.recommended).toBeNull();
  });
});

describe('round 4', () => {
  it('tags a word pair with both sounds, in the order of the pair', async () => {
    const { soundTag } = await import('./wordReason');
    expect(soundTag({ kind: 'minimal_pair', word: 'right / light', weak_phones: ['L', 'R'] })).toBe('/r/ vs /l/');
    expect(soundTag({ kind: 'minimal_pair', word: 'light / right', weak_phones: ['L', 'R'] })).toBe('/l/ vs /r/');
    expect(soundTag({ kind: 'word', word: 'lemon', weak_phones: ['L'] })).toBe('/l/');
  });

  it('course complete adds the practice total and the streak row', () => {
    render(
      <MemoryRouter>
        <LessonComplete
          outcome={{ lesson_id: 'r-and-l-6', course_id: 'r-and-l', completed: true, score_0_100: 88, course_progress_before_0_1: 0.833, course_progress_after_0_1: 1, next_lesson_id: null, next_course_id: 'th-sounds' }}
          streak={{ before_days: 3, after_days: 3, increased: false }}
          courseName="R and L"
          lessonIndex={6}
          totals={{ lessons: 6, minutes: 30 }}
          recordings={7}
          onNext={() => undefined}
          nextLabel="Start TH sounds"
          nextBusy={false}
          onToday={() => undefined}
          onDetails={() => undefined}
        />
      </MemoryRouter>,
    );
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent('6 lessons, about 30 minutes of practice.');
    expect(dialog).toHaveTextContent('days in a row');
  });
});
