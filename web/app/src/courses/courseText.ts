import { getLocale, t } from '../i18n/i18n';
import { skillLabel } from '../practice/kinds';
import type { CourseSummary, Lesson } from './api';

/**
 * Course and lesson names come from the API as i18n keys (`course.r_and_l.title`). The
 * `course.*` keys ship with the backend; until a key exists, show a readable fallback instead
 * of the raw key.
 */
function tOr(key: string, fallback: string, values?: Record<string, string | number>): string {
  const s = t(key, values);
  return s === key ? fallback : s;
}

const UPPER = new Set(['r', 'l', 'th', 'v']);

/** `r-and-l` -> "R and L", `th-sounds` -> "TH sounds", `for-you` -> "For you". */
export function humaniseId(id: string): string {
  const words = id.split(/[-_]/).filter(Boolean);
  const out = words.map((w, i) => (UPPER.has(w) ? w.toUpperCase() : i === 0 ? w[0].toUpperCase() + w.slice(1) : w));
  return out.join(' ');
}

/** "L vs R, R (onset) and TH" from skill ids (first three). */
export function skillsLine(skills: string[]): string {
  const names = [...new Set(skills.map((s) => skillLabel(s)).filter((s): s is string => !!s))].slice(0, 3);
  return new Intl.ListFormat(getLocale(), { type: 'conjunction' }).format(names);
}

export function courseTitle(c: Pick<CourseSummary, 'id' | 'title_key'>): string {
  return tOr(c.title_key, humaniseId(c.id));
}

export function courseDescription(c: Pick<CourseSummary, 'description_key' | 'skills' | 'kind'>): string {
  const fallback = c.kind === 'generated' ? t('courses.forYou.desc') : t('courses.skills', { skills: skillsLine(c.skills) });
  return tOr(c.description_key, fallback);
}

export function lessonTitle(l: Pick<Lesson, 'title_key' | 'order'>): string {
  return tOr(l.title_key, t('lesson.fallbackTitle', { n: l.order }), { n: l.order });
}
