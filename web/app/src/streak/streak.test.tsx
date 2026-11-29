import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RollingNumber } from './RollingNumber';
import { StreakFlame } from './StreakFlame';
import { readSeen, SEEN_KEY, seenAfterVisit, shouldCelebrateOnToday, streakIncreased, writeSeen } from './streakSeen';

afterEach(() => {
  localStorage.clear();
  vi.useRealTimers();
});

describe('streak increase', () => {
  it('trusts the server flag only when the count really went up', () => {
    expect(streakIncreased({ before_days: 2, after_days: 3, increased: true })).toBe(true);
    expect(streakIncreased({ before_days: 3, after_days: 3, increased: false })).toBe(false);
    expect(streakIncreased({ before_days: 3, after_days: 3, increased: true })).toBe(false);
    expect(streakIncreased(null)).toBe(false);
    expect(streakIncreased(undefined)).toBe(false);
  });
});

describe('Today: once per new day', () => {
  const s = (days: number, today = true) => ({ current_days: days, practiced_today: today });

  it('plays when the streak grew since it was last seen on another day', () => {
    expect(shouldCelebrateOnToday({ days: 2, date: '2026-11-28' }, s(3), '2026-11-29')).toBe(true);
    expect(shouldCelebrateOnToday({ days: 2, date: '' }, s(3), '2026-11-29')).toBe(true);
  });

  it('does not play twice on the same day, without practice today, or at 0', () => {
    expect(shouldCelebrateOnToday({ days: 3, date: '2026-11-29' }, s(3), '2026-11-29')).toBe(false);
    expect(shouldCelebrateOnToday({ days: 2, date: '2026-11-29' }, s(3), '2026-11-29')).toBe(false);
    expect(shouldCelebrateOnToday({ days: 2, date: '2026-11-28' }, s(2, false), '2026-11-29')).toBe(false);
    expect(shouldCelebrateOnToday(null, s(0), '2026-11-29')).toBe(false);
  });

  it('stores what was shown so the next visit decides correctly', () => {
    // Played: remember the day.
    expect(seenAfterVisit({ days: 2, date: '' }, 3, '2026-11-29', true)).toEqual({ days: 3, date: '2026-11-29' });
    // Streak changed without a celebration (e.g. reset): keep the last celebration day.
    expect(seenAfterVisit({ days: 5, date: '2026-11-20' }, 0, '2026-11-29', false)).toEqual({ days: 0, date: '2026-11-20' });
    // Nothing new: nothing to write.
    expect(seenAfterVisit({ days: 3, date: '2026-11-29' }, 3, '2026-11-29', false)).toBeNull();
  });

  it('round-trips through localStorage and survives junk', () => {
    expect(readSeen()).toBeNull();
    writeSeen({ days: 4, date: '2026-11-29' });
    expect(readSeen()).toEqual({ days: 4, date: '2026-11-29' });
    localStorage.setItem(SEEN_KEY, '{not json');
    expect(readSeen()).toBeNull();
    // A whole visit: first land after an increase plays once, the second land does not.
    writeSeen({ days: 2, date: '2026-11-28' });
    const first = shouldCelebrateOnToday(readSeen(), s(3), '2026-11-29');
    writeSeen(seenAfterVisit(readSeen(), 3, '2026-11-29', first)!);
    expect(first).toBe(true);
    expect(shouldCelebrateOnToday(readSeen(), s(3), '2026-11-29')).toBe(false);
  });
});

describe('StreakFlame', () => {
  it('celebrates with a polite announcement in words', () => {
    vi.useFakeTimers();
    render(<StreakFlame days={3} from={2} celebrate />);
    expect(screen.getByTestId('streak-flame')).toHaveAttribute('data-celebrate', 'true');
    act(() => vi.advanceTimersByTime(500));
    expect(screen.getByRole('status')).toHaveTextContent('Your streak is now 3 days.');
  });

  it('shows the final state at once under reduced motion', () => {
    vi.useFakeTimers();
    const mm = window.matchMedia;
    window.matchMedia = ((q: string) => ({ matches: q.includes('reduce'), media: q, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
    render(<StreakFlame days={3} from={2} celebrate />);
    expect(screen.getByTestId('streak-flame')).not.toHaveAttribute('data-celebrate');
    expect(screen.getByTestId('streak-flame')).toHaveTextContent('3');
    act(() => vi.advanceTimersByTime(100));
    expect(screen.getByRole('status')).toHaveTextContent('Your streak is now 3 days.');
    window.matchMedia = mm;
  });

  it('is grey and still at 0', () => {
    render(<StreakFlame days={0} />);
    expect(screen.getByTestId('streak-flame')).not.toHaveAttribute('data-lit');
  });

  it('rolls only the digits that change', () => {
    const { container } = render(<RollingNumber from={9} to={10} play />);
    expect(container.querySelectorAll('[data-rolling]')).toHaveLength(2);
    const { container: c2 } = render(<RollingNumber from={12} to={13} play />);
    expect(c2.querySelectorAll('[data-rolling]')).toHaveLength(1);
  });
});
