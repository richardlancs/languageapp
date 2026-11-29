import { Icon } from '../components/Icon';
import { useT } from '../i18n/useT';
import rs from '../results/Results.module.css';
import s from './PhoneDashboard.module.css';

/** The learner on the phone: a Japanese speaker five days into a streak, lesson 3 of 8. */
const STREAK_DAYS = 5;
const LESSON = 3;
const LESSONS = 8;
const MINUTES = 4;
/** Monday 23 to Sunday 29 November 2026; Monday to Friday practiced, today is Friday. */
const WEEK = Array.from({ length: 7 }, (_, i) => new Date(Date.UTC(2026, 10, 23 + i)));
const TODAY = 4;
const WORDS = [
  { word: 'right', verdict: 'miss' },
  { word: 'light', verdict: 'close' },
  { word: 'rice', verdict: 'miss' },
] as const;

/**
 * The central object of the landing hero: a phone showing the app's home screen (Today), with
 * the streak, today's lesson and its Continue button, course progress, words to practice and a
 * word of encouragement. It reuses the app's own pieces: the streak icon, the word boxes and
 * verdict underlines from the result screen, the progress bar and the bottom tab bar.
 * The screen is decorative (aria-hidden); the figure's caption, set by the parent, is the text
 * alternative. It has no `.btn.primary`, so the page keeps one primary action in view.
 */
export function PhoneDashboard() {
  const { t, locale } = useT();
  const day = new Intl.DateTimeFormat(locale, { weekday: 'narrow', timeZone: 'UTC' });
  const pct = new Intl.NumberFormat(locale, { style: 'percent' }).format((LESSON - 1) / LESSONS);
  return (
    <div className={s.phone}>
      <span className={s.buttonTop} />
      <span className={s.buttonMid} />
      <div className={s.screen} aria-hidden="true">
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

          <div className={s.head}>
            <span className={s.greeting}>{t('landing.phone.greeting', { name: 'Aiko' })}</span>
            <span className={s.today}>{t('nav.today')}</span>
          </div>

          <div className={s.streak}>
            <span className={s.flame}>
              <Icon name="streak" />
            </span>
            <span className={s.streakText}>
              <strong>{t('landing.phone.streak', { days: STREAK_DAYS })}</strong>
              <span className={s.week}>
                {WEEK.map((d, i) => (
                  <span key={i} className={s.day} data-done={i <= TODAY || undefined} data-today={i === TODAY || undefined}>
                    {day.format(d)}
                  </span>
                ))}
              </span>
            </span>
          </div>

          <div className={s.lesson}>
            <span className={s.eyebrow}>{t('landing.phone.lesson')}</span>
            <span className={s.course}>{t('landing.phone.course')}</span>
            <span className={s.meta}>
              {t('landing.phone.lessonOf', { n: LESSON, total: LESSONS })} · {t('landing.phone.minutes', { minutes: MINUTES })}
            </span>
            <span className={s.progressRow}>
              <span>{t('landing.phone.progress')}</span>
              <span>{pct}</span>
            </span>
            <span className={`pbar ${s.pbar}`}>
              <i style={{ width: `${((LESSON - 1) / LESSONS) * 100}%` }} />
            </span>
            <span className={s.continue}>{t('common.continue')}</span>
          </div>

          <div className={s.words}>
            <span className={s.wordsTitle}>{t('landing.phone.words')}</span>
            <span className={s.wordRow} lang="en">
              {WORDS.map((w) => (
                <span key={w.word} className={`${rs.word} ${s.word}`} data-verdict={w.verdict}>
                  {w.word}
                </span>
              ))}
            </span>
          </div>

          <p className={s.cheer}>
            <Icon name="trend-up" /> {t('landing.phone.cheer')}
          </p>

          <div className={s.tabs}>
            <span className={s.tab} data-active>
              {t('nav.today')}
            </span>
            <span className={s.tab}>{t('nav.practice')}</span>
            <span className={s.tab}>{t('nav.speak')}</span>
            <span className={s.tab}>{t('nav.progress')}</span>
          </div>
          <span className={s.home} />
        </div>

        {/* Glass: the window's reflection across the screen. */}
        <span className={s.glare} />
      </div>
    </div>
  );
}
