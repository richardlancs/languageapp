import type { Streak } from '../api/types';
import type { StreakChange } from '../courses/api';

/**
 * When to play the streak celebration.
 *
 * - After a session: the server says so (`SessionSummary.streak.increased`).
 * - On Today: once, the first time the learner lands after the streak went up. The last streak
 *   they were shown is kept in localStorage with the day it was seen, so a new day plays at most
 *   once (and a celebration already seen on the summary screen is not repeated on Today).
 */
export const SEEN_KEY = 'cs_streak_seen';

export interface SeenStreak {
  days: number;
  /** Local day (YYYY-MM-DD in the learner's time zone) a celebration last played; '' if never. */
  date: string;
}

export function streakIncreased(change: StreakChange | null | undefined): boolean {
  return !!change && change.increased && change.after_days > change.before_days;
}

/** YYYY-MM-DD for `now` in time zone `tz`. */
export function localDay(now: Date, tz: string): string {
  try {
    return new Intl.DateTimeFormat('en-CA', { timeZone: tz, year: 'numeric', month: '2-digit', day: '2-digit' }).format(now);
  } catch {
    return now.toISOString().slice(0, 10);
  }
}

/** Should Today play the celebration, given what was last seen on this device? */
export function shouldCelebrateOnToday(seen: SeenStreak | null, streak: Pick<Streak, 'current_days' | 'practiced_today'>, today: string): boolean {
  if (!streak.practiced_today || streak.current_days < 1) return false;
  if (!seen) return true;
  return streak.current_days > seen.days && seen.date !== today;

}

export function readSeen(storage: Pick<Storage, 'getItem'> | null = safeStorage()): SeenStreak | null {
  try {
    const raw = storage?.getItem(SEEN_KEY);
    if (!raw) return null;
    const v = JSON.parse(raw) as Partial<SeenStreak>;
    return typeof v.days === 'number' && typeof v.date === 'string' ? { days: v.days, date: v.date } : null;
  } catch {
    return null;
  }
}

export function writeSeen(seen: SeenStreak, storage: Pick<Storage, 'setItem'> | null = safeStorage()) {
  try {
    storage?.setItem(SEEN_KEY, JSON.stringify(seen));
  } catch {
    // private mode: the celebration may play again next visit, which is harmless
  }
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

/**
 * What to store after Today showed the streak (null: nothing to write). The day only moves when a
 * celebration plays, so a streak that grows later the same day does not play a second time.
 */
export function seenAfterVisit(seen: SeenStreak | null, days: number, today: string, played: boolean): SeenStreak | null {
  if (played) return { days, date: today };
  if (!seen || seen.days !== days) return { days, date: seen?.date ?? '' };
  return null;
}
