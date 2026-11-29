import { Icon } from '../components/Icon';
import { useT } from '../i18n/useT';
import rs from '../results/Results.module.css';
import s from './PhoneResult.module.css';

/**
 * The central object of the landing hero: a phone showing one real result screen, a drill on
 * /r/ vs /l/ for the word "right". The markup and classes follow results/ResultsView.tsx (word
 * box, phone chips, verdict colours, play buttons) so the mockup looks like the product.
 * The screen is decorative (aria-hidden); the figure's caption, set by the parent, is the text
 * alternative.
 */
export function PhoneResult() {
  const { t } = useT();
  return (
    <div className={s.phone}>
      <span className={s.buttonTop} />
      <span className={s.buttonMid} />
      <div className={s.screen} aria-hidden="true">
        <span className={s.island} />
        <div className={s.content}>
          <p className={s.pair}>{t('landing.phone.pair')}</p>
          <div className={s.wordRow} lang="en">
            <span className={rs.word} data-verdict="good">
              {t('landing.phone.word')}
            </span>
          </div>

          <div className={s.card}>
            <div className={s.take}>
              <span className={s.takeLabel}>{t('landing.phone.lastTake')}</span>
              <span className={`${rs.chip} ${s.chip} ${s.past} v-miss`} data-verdict="miss">
                <span className={rs.sym}>r</span>
                <small>
                  <Icon name="cross" /> {t('verdict.said', { phone: 'l' })}
                </small>
              </span>
            </div>
            <div className={`${s.take} ${s.latest}`}>
              <span className={s.takeLabel}>{t('landing.phone.thisTake')}</span>
              <span className={`${rs.chip} ${s.chip} v-good`} data-verdict="good">
                <span className={rs.sym}>r</span>
                <small>
                  <Icon name="check" /> {t('verdict.good')}
                </small>
              </span>
            </div>
            <p className={`${s.improved} ${s.latest}`}>
              <Icon name="trend-up" /> {t('landing.phone.improved')}
            </p>
          </div>

          <div className={s.tip}>
            <span className={s.tipIcon}>
              <Icon name="coach" />
            </span>
            <div>
              <p className={s.tipTitle}>{t('landing.hero.chip')}</p>
              <p>{t('landing.phone.tip')}</p>
            </div>
          </div>

          <div className={s.play}>
            <span className={s.btn}>
              <Icon name="play" /> {t('results.play.example')}
            </span>
            <span className={s.btn}>
              <Icon name="play" /> {t('results.play.yours')}
            </span>
          </div>
        </div>
        {/* Glass: the window's reflection across the screen. */}
        <span className={s.glare} />
      </div>
    </div>
  );
}
