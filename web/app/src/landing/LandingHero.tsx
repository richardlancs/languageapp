import { Link } from 'react-router';
import { useT } from '../i18n/useT';
import { PhoneResult } from './PhoneResult';
import deskWall from './hero/desk-wall.webp';
import s from './LandingHero.module.css';

/**
 * Landing hero, composed as one photographic still life around one central object:
 *   far   – a real room (white wall, desk lamp, plant), out of focus behind the phone
 *   mid   – the desk top the phone stands on, in focus only around the stand
 *   close – the near edge of the desk, softened again by the same depth of field
 * The phone stands in a stone block on the desk. One light source, a window to the left of
 * the camera: highlights on left edges, every shadow falls to the right and back.
 */
export function LandingHero() {
  const { t } = useT();
  return (
    <section aria-labelledby="landing-hero-h" className={s.hero}>
      <div className={s.scene} aria-hidden="true">
        {/* One photo, drawn twice: a blurred room, and a sharp band of desk where the phone stands. */}
        <img className={s.far} src={deskWall} width={900} height={619} alt="" fetchPriority="high" decoding="async" />
        <img className={s.focus} src={deskWall} width={900} height={619} alt="" decoding="async" />
      </div>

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

      <figure className={`${s.figure} ${s.reveal}`}>
        <div className={s.object}>
          <span className={s.wallShadow} aria-hidden="true" />
          <span className={s.deskShadow} aria-hidden="true" />
          <div className={s.device}>
            <PhoneResult />
          </div>
          <div className={s.block} aria-hidden="true">
            <span className={s.blockTop}>
              <span className={s.slot} />
            </span>
            <span className={s.blockFront} />
          </div>
        </div>
        <figcaption className="visually-hidden">
          {t('landing.phone.label')} {t('landing.hero.chip')}: {t('landing.phone.tip')}
        </figcaption>
      </figure>
    </section>
  );
}
