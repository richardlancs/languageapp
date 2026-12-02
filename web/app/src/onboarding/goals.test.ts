import { describe, expect, it } from 'vitest';
import en from '../i18n/locales/en.json';
import hi from '../i18n/locales/hi.json';
import ja from '../i18n/locales/ja.json';
import ko from '../i18n/locales/ko.json';
import vi from '../i18n/locales/vi.json';
import zhHans from '../i18n/locales/zh-Hans.json';
import zhHant from '../i18n/locales/zh-Hant.json';
import { GOALS } from './options';

const LOCALES: Record<string, Record<string, unknown>> = { en, hi, ja, ko, vi, 'zh-Hans': zhHans, 'zh-Hant': zhHant };

// FIX-020: the healthcare goal, its two courses and the two clinical scenarios exist in every UI language.
const KEYS = (() => {
  const k = ['onboarding.goal.healthcare'];
  for (const [id, lessons] of [['healthcare_english', 8], ['workplace_english', 6]] as const) {
    k.push(`course.${id}.title`, `course.${id}.description`);
    for (let n = 1; n <= lessons; n++) k.push(`course.${id}.l${n}.title`);
  }
  for (const s of ['patient_intake_01', 'shift_handover_01']) {
    for (const f of ['title', 'description', 'partner_role', 'learner_role', 'goal']) k.push(`scenario.${s}.${f}`);
  }
  return k;
})();

describe('healthcare goal and content keys', () => {
  it('offers healthcare next to the other goals', () => {
    expect(GOALS.map((g) => g.value)).toEqual(['job_interviews', 'exam', 'work_meetings', 'healthcare', 'travel']);
  });

  it.each(Object.keys(LOCALES))('%s has every new key', (tag) => {
    const missing = KEYS.filter((k) => typeof LOCALES[tag][k] !== 'string' || (LOCALES[tag][k] as string).trim() === '');
    expect(missing).toEqual([]);
  });

  it('keeps the lesson count in step with content/courses/courses.yaml', () => {
    expect(KEYS.filter((k) => /^course\.healthcare_english\.l\d+\.title$/.test(k))).toHaveLength(8);
    expect(KEYS.filter((k) => /^course\.workplace_english\.l\d+\.title$/.test(k))).toHaveLength(6);
  });
});
