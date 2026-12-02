import { getLocale, t } from '../i18n/i18n';
import { skillName } from '../i18n/skillName';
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

/** Skill names joined for the locale, first three. */
export function skillsLine(skills: string[]): string {
  const names = [...new Set(skills.map((s) => skillName(s)).filter((s): s is string => !!s))].slice(0, 3);
  return new Intl.ListFormat(getLocale(), { type: 'conjunction' }).format(names);
}

export function courseTitle(c: Pick<CourseSummary, 'id' | 'title_key'>): string {
  return keepTogether(tOr(c.title_key, humaniseId(c.id)));
}

export function courseDescription(c: Pick<CourseSummary, 'description_key' | 'skills' | 'kind'>): string {
  const fallback = c.kind === 'generated' ? t('courses.forYou.desc') : t('courses.skills', { skills: skillsLine(c.skills) });
  return tOr(c.description_key, fallback);
}

export function lessonTitle(l: Pick<Lesson, 'title_key' | 'order'>): string {
  return tOr(l.title_key, t('lesson.fallbackTitle', { n: l.order }), { n: l.order });
}

/** A skill id as its one learner-facing name ("Final D (as in bed)"); kept for course and lesson screens. */
export function friendlySkill(skill: string): string {
  return skillName(skill);
}

/** Several skills in plain words, joined for the locale ("L at the start of words and R at the end of words"). */
export function friendlySkills(skills: string[]): string {
  const names = [...new Set(skills.map(friendlySkill))].slice(0, 2);
  return new Intl.ListFormat(getLocale(), { type: 'conjunction' }).format(names);
}

/** Course names keep short words together: "R and L" never splits across lines. */
export function keepTogether(name: string): string {
  const w = name.split(' ');
  return w.reduce((out, word, i) => (i === 0 ? word : out + (word.length <= 3 || w[i - 1].length <= 3 ? ' ' : ' ') + word), '');
}
