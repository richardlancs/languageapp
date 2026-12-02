import { getLocale } from './i18n';

/** `YYYY-MM-DD` (a calendar day, no time zone) as a Date at UTC midnight, for formatting with `timeZone: 'UTC'`. */
function parseIsoDay(iso: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  if (!m) return null;
  return new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])));
}

export type DayStyle = 'narrow' | 'short' | 'long';

/**
 * A calendar day (`YYYY-MM-DD` from the API) in the learner's UI language, never as an ISO date:
 *  - `narrow`: the weekday initial ("W"), for compact strips (hide it from screen readers);
 *  - `short`: "Wed 25 Nov";
 *  - `long`: "Wednesday 25 November", for screen readers.
 * Falls back to an empty string for anything that is not an ISO day.
 */
export function formatDay(iso: string, style: DayStyle = 'short'): string {
  const d = parseIsoDay(iso);
  if (!d) return '';
  const opts: Intl.DateTimeFormatOptions =
    style === 'narrow'
      ? { weekday: 'narrow' }
      : style === 'long'
        ? { weekday: 'long', day: 'numeric', month: 'long' }
        : { weekday: 'short', day: 'numeric', month: 'short' };
  return new Intl.DateTimeFormat(getLocale() === 'en' ? 'en-GB' : getLocale(), { ...opts, timeZone: 'UTC' }).format(d);
}
