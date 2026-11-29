import { Link } from 'react-router';
import { Icon } from '../components/Icon';
import { useT } from '../i18n/useT';
import { PhoneResult } from './PhoneResult';
import s from './LandingHero.module.css';

/**
 * Landing hero, built in depth order around one central object:
 *   far   – blurred, colour-graded backdrop (one swappable image, --hero-far-image)
 *   mid   – a soft waveform, then the phone standing on a stone stand with a contact shadow
 *   close – one slightly defocused chip overlapping the phone's edge
 * One light source, top left: every highlight sits top-left and every shadow falls down-right.
 */
export function LandingHero() {
  const { t } = useT();
  return (
    <section aria-labelledby="landing-hero-h" className={s.hero}>
      <div className={s.far} aria-hidden="true" />

      <div className={s.copy}>
        <h1 id="landing-hero-h" className={`${s.title} ${s.reveal}`}>
          {t('landing.hero.title')}
        </h1>
        <p className={`${s.lead} ${s.reveal}`}>{t('landing.hero.lead')}</p>
        <div className={`${s.actions} ${s.reveal}`}>
          <Link className="btn primary" to="/signup">
            {t('landing.hero.cta')}
          </Link>
          <Link className={s.login} to="/login">
            {t('landing.hero.login')}
          </Link>
        </div>
      </div>

      <div className={`${s.stage} ${s.reveal}`}>
        <svg className={s.wave} viewBox="0 0 600 120" preserveAspectRatio="none" aria-hidden="true" focusable="false">
          <path d="M0 60 C 40 60 55 30 80 30 S 115 92 145 92 S 175 16 205 16 S 245 104 275 104 S 310 24 340 24 S 375 88 405 88 S 440 38 470 38 S 510 74 540 74 S 575 60 600 60" />
        </svg>

        <figure className={s.figure}>
          <div className={s.object}>
            <PhoneResult />
            <div className={s.stand} aria-hidden="true">
              <span className={s.standTop}>
                <span className={s.contactSoft} />
                <span className={s.contactCore} />
              </span>
              <span className={s.standFront} />
            </div>
            <span className={s.groundShadow} aria-hidden="true" />
          </div>
          <figcaption className="visually-hidden">
            {t('landing.phone.label')} {t('landing.hero.chip')}: {t('landing.phone.tip')}
          </figcaption>
        </figure>

        {/* Decorative: its text is in the figure caption above, unblurred. */}
        <div className={s.chip} aria-hidden="true">
          <span className={s.chipIcon}>
            <Icon name="coach" />
          </span>
          {t('landing.hero.chip')}
        </div>
      </div>
    </section>
  );
}
