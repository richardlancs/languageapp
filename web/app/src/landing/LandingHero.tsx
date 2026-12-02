import { useT } from '../i18n/useT';
import { QuietLink, StartLink } from './AuthLinks';
import { PhoneDashboard } from './PhoneDashboard';
import desk1200 from './hero/desk-wall-1200.webp';
import desk2000 from './hero/desk-wall-2000.webp';
import leafShadow from './hero/leaf-shadow.jpg';
import notebook from './hero/notebook.webp';
import s from './LandingHero.module.css';

/**
 * Landing hero, composed as one photographic still life in three planes:
 *   background – a real room (white wall, desk lamp, plant, leaf shadows), well out of focus
 *   middle     – the band of desk the phone stands on, the walnut stand and the phone: sharp
 *   foreground – the learner's open notebook and pen, nearer than the phone, very soft and
 *                running off the frame, drawn over the stand's corner
 * One light source, a window to the left: highlights on left edges, shadows fall to the right.
 * The header floats over the top of the photo (see Landing.module.css).
 */
/** The room photo at two widths; it is drawn at least 1000 px wide (see --img-w). */
const photo = {
  src: desk2000,
  srcSet: `${desk1200} 1200w, ${desk2000} 2000w`,
  sizes: '(max-width: 1000px) 1000px, 120vw',
  width: 2000,
  height: 1375,
} as const;

export function LandingHero() {
  const { t, locale } = useT();
  return (
    <section aria-labelledby="landing-hero-h" className={s.hero}>
      <div className={s.scene} aria-hidden="true">
        {/* One photo, drawn twice: a blurred room, and a sharp band of desk where the phone stands. */}
        <img className={s.far} {...photo} alt="" fetchPriority="high" />
        <img className={s.focus} {...photo} alt="" />
        {/* Daylight through leaves outside the window, falling on the wall (a real shadow, photographed). */}
        <img className={s.leaves} src={leafShadow} width={340} height={620} alt="" />
      </div>

      <div className={s.stage}>
        <div className={s.copy}>
          <h1 id="landing-hero-h" className={`${s.title} ${s.reveal}`}>
            {t('landing.hero.title')}
          </h1>
          <p className={`${s.sub} ${s.reveal}`}>{t('landing.hero.sub')}</p>
          <div className={`${s.actions} ${s.reveal}`}>
            <StartLink to="/signup">{t('landing.hero.cta')}</StartLink>
            <span className={s.login}>
              <QuietLink to="/login" variant="hero">
                {t('landing.hero.login')}
              </QuietLink>
            </span>
          </div>
        </div>

        <figure className={`${s.figure} ${s.reveal}`}>
          <div className={s.object}>
            <span className={s.deskShadow} aria-hidden="true" />
            <div className={s.device}>
              <PhoneDashboard />
            </div>
            <div className={s.block} aria-hidden="true">
              <span className={s.blockTop}>
                <span className={s.slot} />
              </span>
              <span className={s.blockFront} />
              <span className={s.contact} />
            </div>
          </div>
          <figcaption className="visually-hidden">{t(locale === 'ja' ? 'landing.phone.label' : 'landing.phone.labelTh')}</figcaption>
        </figure>
      </div>

      {/* Close layer: the learner's open notebook and pen, in front of everything, out of focus. */}
      <div className={s.near} aria-hidden="true">
        <img className={s.notebook} src={notebook} width={900} height={298} alt="" />
      </div>
    </section>
  );
}
