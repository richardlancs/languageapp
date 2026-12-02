import { useLayoutEffect, useRef, type RefObject } from 'react';
import type { Streak } from '../api/types';
import { Icon, type IconName } from '../components/Icon';
import type { CourseSummary, PracticeWord } from '../courses/api';
import { CourseBadge, CourseMeter } from '../courses/CourseParts';
import { courseTitle } from '../courses/courseText';
import { WordsToPractice } from '../courses/WordsToPractice';
import { useT } from '../i18n/useT';
import { streakText } from '../session/Today';
import { StreakFlame } from '../streak';
import s from './PhoneDashboard.module.css';

/**
 * Seed data for the phone: a learner five days into a streak, two lessons into a six-lesson
 * course that follows the UI language (see COURSES), with three words the engine would pick.
 */
type Phone = PracticeWord['weak_phones'][number];
const COURSE_BASE = {
  kind: 'authored',
  lesson_count: 6,
  lessons_completed: 2,
  progress_0_1: 2 / 6,
  locked: false,
  // Recommended goes on the For you course in the real Today, not on the one you continue.
  recommended: false,
  estimated_minutes: 24,
  status: 'in_progress',
  last_activity_at: '2026-11-27T08:10:00Z',
} as const;
/** Japanese UI: the R and L course, whose first lessons are written for Japanese speakers. Every other language: TH sounds, hard for most learners. */
const COURSES: Record<'ja' | 'other', { course: CourseSummary; words: readonly [string, string, string]; phones: readonly [Phone, Phone, Phone] }> = {
  ja: {
    course: {
      ...COURSE_BASE,
      id: 'r-and-l',
      title_key: 'course.r_and_l.title',
      description_key: 'course.r_and_l.description',
      skills: ['contrast:L-R', 'phone:R@onset', 'phone:L@onset', 'phone:L@coda'],
      next_lesson_id: 'r-and-l-3',
    } as CourseSummary,
    words: ['right', 'light', 'rice'],
    phones: ['R', 'L', 'R'],
  },
  other: {
    course: {
      ...COURSE_BASE,
      id: 'th-sounds',
      title_key: 'course.th_sounds.title',
      description_key: 'course.th_sounds.description',
      skills: ['phone:TH', 'phone:DH', 'contrast:TH-S', 'contrast:DH-D'],
      next_lesson_id: 'th-sounds-3',
    } as CourseSummary,
    words: ['think', 'brother', 'three'],
    phones: ['TH', 'DH', 'TH'],
  },
};
const STREAK: Streak = { current_days: 5, best_days: 9, practiced_today: true, timezone: 'Asia/Tokyo' } as Streak;
function seedWords(c: (typeof COURSES)['ja']): PracticeWord[] {
  return c.words.map(
    (word, i): PracticeWord => ({
      word,
      item_id: `00000000-0000-4000-8000-00000000000${i + 1}`,
      content_id: `landing-${word}`,
      kind: 'word',
      weakness_0_1: 0.7 - i * 0.1,
      // Reasons with short, time-independent text, so each fits one line.
      reason: i === 1 ? 'new_word' : 'recent_misses',
      reasons: i === 1 ? ['new_word', 'weak_phones'] : ['recent_misses', 'weak_phones'],
      last_practiced_at: '2026-11-27T08:10:00Z',
      weak_phones: [c.phones[i]],
      attempts: 3 - i,
    }),
  );
}
/** The app's bottom navigation on phones (App.tsx NAV), Today selected. */
const NAV: { label: string; icon: IconName }[] = [
  { label: 'nav.today', icon: 'home' },
  { label: 'nav.courses', icon: 'path' },
  { label: 'nav.practice', icon: 'target' },
  { label: 'nav.speak', icon: 'coach' },
  { label: 'nav.progress', icon: 'trend-up' },
];

/**
 * The central object of the landing hero: a phone showing the app's Today screen for a returning
 * learner, built from the app's own pieces with seed data: the "Continue your course" card (badge,
 * course meter, next lesson, actions), the streak card with the StreakFlame, the Words to practice
 * card and the five-tab bottom navigation.
 * The screen is decorative: aria-hidden and inert (its links can't be reached), and the figure's
 * caption, set by the parent, is the text alternative. Its filled button is drawn with this file's
 * own class, not `.btn.primary`, so the page keeps one primary action in view.
 */
/**
 * Like a real scrolled screen, the page runs on under the tab bar; but nothing may show half-cut.
 * Every card (and every row of the words list) that does not end above the tab bar is hidden,
 * and a words card with no row that fits goes too. Re-run when the screen resizes or the
 * language changes the text.
 */
function useEndAboveTabs(page: RefObject<HTMLDivElement | null>, tabs: RefObject<HTMLDivElement | null>) {
  useLayoutEffect(() => {
    const el = page.current;
    const bar = tabs.current;
    if (!el || !bar || typeof ResizeObserver === 'undefined') return;
    const fit = () => {
      const limit = bar.getBoundingClientRect().top;
      const items = [...el.querySelectorAll<HTMLElement>(':scope > *, li')];
      for (const x of items) delete x.dataset.cut;
      for (const card of [...el.children] as HTMLElement[]) {
        const rows = [...card.querySelectorAll<HTMLElement>('li')];
        if (rows.length) {
          for (const r of rows) if (r.getBoundingClientRect().bottom > limit) r.dataset.cut = '';
          const kept = rows.filter((r) => !('cut' in r.dataset));
          if (!kept.length) card.dataset.cut = '';
        } else if (card.getBoundingClientRect().bottom > limit) {
          card.dataset.cut = '';
        }
      }
    };
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    ro.observe(bar);
    return () => ro.disconnect();
  });
}

export function PhoneDashboard() {
  const { t, locale } = useT();
  const seed = COURSES[locale === 'ja' ? 'ja' : 'other'];
  const course = seed.course;
  const words = seedWords(seed);
  const title = courseTitle(course);
  const page = useRef<HTMLDivElement>(null);
  const tabs = useRef<HTMLDivElement>(null);
  useEndAboveTabs(page, tabs);
  return (
    <div className={s.phone}>
      <span className={s.buttonTop} />
      <span className={s.buttonMid} />
      <div className={s.screen} aria-hidden="true" inert>
        <span className={s.island} />
        <div className={s.content}>
          <div className={s.status}>
            <span>9:41</span>
            <span className={s.indicators}>
              <span className={s.signal}>
                <i />
                <i />
                <i />
                <i />
              </span>
              <span className={s.battery} />
            </span>
          </div>

          <div className={s.page} ref={page}>
            <p className={s.title}>{t('nav.today')}</p>

            <div className="card hero-card today-course">
              <p className="eyebrow">{t('home.back.continue')}</p>
              <CourseBadge course={course} />
              <p className={s.courseTitle}>{title}</p>
              <CourseMeter course={course} label={t('courses.progressLabel', { course: title })} />
              <p className="today-meta">
                <Icon name="path" /> {t('home.back.next', { n: 3, total: course.lesson_count })}
              </p>
              <div className={s.actions}>
                <span className="btn">{t('home.link.courses')}</span>
                <span className={`btn ${s.filled}`}>{t('courses.continueLesson', { n: 3 })}</span>
              </div>
            </div>

            <div className="card today-streak">
              <div className="today-streak-main">
                <StreakFlame days={STREAK.current_days} size="md" />
                <p className="streak-line">{streakText(STREAK)}</p>
              </div>
            </div>

            <WordsToPractice words={words} limit={3} headingLevel={3} />
          </div>

          <div className={s.tabs} ref={tabs}>
            {NAV.map((n, i) => (
              <span key={n.label} className={s.tab} data-active={i === 0 || undefined}>
                <Icon name={n.icon} />
                <span>{t(n.label)}</span>
              </span>
            ))}
          </div>
          <span className={s.home} />
        </div>

        {/* Glass: the window's reflection across the screen. */}
        <span className={s.glare} />
      </div>
    </div>
  );
}
