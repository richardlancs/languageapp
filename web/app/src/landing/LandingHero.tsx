import { Link } from 'react-router';
import { useT } from '../i18n/useT';
import { PhoneResult } from './PhoneResult';
import desk1200 from './hero/desk-wall-1200.webp';
import desk2000 from './hero/desk-wall-2000.webp';
import leafShadow from './hero/leaf-shadow.jpg';
import notebook from './hero/notebook.webp';
import s from './LandingHero.module.css';

/**
 * Landing hero, composed as one photographic still life around one central object:
 *   far   – a real room (white wall, desk lamp, plant, leaf shadows), out of focus
 *   mid   – the desk top the phone stands on, in focus only around the stand
 *   close – the learner's open notebook and pen, nearer than the phone, out of focus
 * The phone stands in a wooden block on the desk. One light source, a window to the left:
 * highlights on left edges, the stand's shadow falls down and to the right.
 */
/** The room photo at two widths; it is drawn at least 1000 px wide (see --img-w). */
const photo = {
  src: desk2000,
  srcSet: `${desk1200} 1200w, ${desk2000} 2000w`,
  sizes: '(max-width: 1000px) 1000px, 100vw',
  width: 2000,
  height: 1375,
} as const;

export function LandingHero() {
  const { t } = useT();
  return (
    <section aria-labelledby="landing-hero-h" className={s.hero}>
      <div className={s.scene} aria-hidden="true">
        {/* One photo, drawn twice: a blurred room, and a sharp band of desk where the phone stands. */}
        <img className={s.far} {...photo} alt="" fetchPriority="high" />
        <img className={s.focus} {...photo} alt="" />
        {/* Daylight through leaves outside the window, falling on the wall (a real shadow, photographed). */}
        <img className={s.leaves} src={leafShadow} width={340} height={620} alt="" />
        {/* Close layer: the learner's open notebook and pen, nearer than the phone, out of focus. */}
        <img className={s.notebook} src={notebook} width={900} height={298} alt="" />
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
          <span className={s.deskShadow} aria-hidden="true" />
          <div className={s.device}>
            <PhoneResult />
          </div>
          <div className={s.block} aria-hidden="true">
            <span className={s.blockTop}>
              <span className={s.slot} />
            </span>
            <span className={s.blockFront} />
            <span className={s.contact} />
          </div>
        </div>
        <figcaption className="visually-hidden">
          {t('landing.phone.label')} {t('landing.hero.chip')}: {t('landing.phone.tip')}
        </figcaption>
      </figure>
    </section>
  );
}
