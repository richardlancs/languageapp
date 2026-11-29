import { getLocale, t } from '../i18n/i18n';
import { skillLabel } from '../practice/kinds';
import { soundName } from './wordReason';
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
  return keepTogether(tOr(c.title_key, humaniseId(c.id)));
}

export function courseDescription(c: Pick<CourseSummary, 'description_key' | 'skills' | 'kind'>): string {
  const fallback = c.kind === 'generated' ? t('courses.forYou.desc') : t('courses.skills', { skills: skillsLine(c.skills) });
  return tOr(c.description_key, fallback);
}

export function lessonTitle(l: Pick<Lesson, 'title_key' | 'order'>): string {
  return tOr(l.title_key, t('lesson.fallbackTitle', { n: l.order }), { n: l.order });
}

const LETTER_PHONES = new Set(['R', 'L', 'V', 'W', 'F', 'S', 'Z', 'T', 'D', 'K', 'P', 'B', 'G', 'M', 'N', 'TH', 'DH', 'SH', 'CH', 'NG']);

/** A phone as learners see it: consonants as letters (R, TH), vowels in plain spelling (/ee/). */
function phoneWord(p: string): string {
  const up = p.toUpperCase();
  if (up === 'DH') return 'TH';
  return LETTER_PHONES.has(up) ? up : soundName(up);
}

/**
 * Skill ids in plain words for learners: `phone:L@onset` -> "L at the start of words",
 * `contrast:L-R` -> "hearing and saying L and R apart", `stress:lexical` -> "word stress".
 */
export function friendlySkill(skill: string): string {
  const [kind, rest = ''] = skill.split(':');
  if (kind === 'contrast') {
    const [a, b = ''] = rest.split('@')[0].split('-');
    return t('lesson.skill.contrast', { a: phoneWord(a), b: phoneWord(b) });
  }
  if (kind === 'phone') {
    const [p, where] = rest.split('@');
    const phone = phoneWord(p);
    if (where === 'onset') return t('lesson.skill.onset', { phone });
    if (where === 'coda') return t('lesson.skill.coda', { phone });
    if (where === 'cluster') return t('lesson.skill.cluster', { phone });
    if (where === 'unstressed') return t('lesson.skill.unstressed', { phone });
    return t('lesson.skill.phone', { phone });
  }
  if (kind === 'stress') return rest === 'sentence' ? t('lesson.skill.sentenceStress') : t('lesson.skill.wordStress');
  if (kind === 'rhythm') return t('lesson.skill.rhythm');
  return skillLabel(skill) ?? skill;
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
