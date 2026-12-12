import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import { Icon } from '../components/Icon';
import { PageTransition, prefersReducedMotion } from '../components/transitions';
import { useT } from '../i18n/useT';
import { QuietLink, StartLink } from './AuthLinks';
import { HowItWorks } from './HowItWorks';
import { SiteHeader } from './SiteHeader';
import { LandingStage } from './stage/LandingStage';
import styles from './Landing.module.css';

/** The six scenes of "From sound to structure", in story order (the 3D stage follows the same order). */
const SCENES = [
  { id: 'speak', label: 'landing.scene.speak' },
  { id: 'listen', label: 'landing.scene.listen' },
  { id: 'see', label: 'landing.scene.see' },
  { id: 'tip', label: 'landing.scene.tip' },
  { id: 'practice', label: 'landing.scene.practice' },
  { id: 'start', label: 'landing.scene.start' },
] as const;

/** "01 · Speak": the mono caption that opens each scene. */
function Eyebrow({ n }: { n: number }) {
  const { t } = useT();
  return (
    <p className={styles.eyebrow}>
      <span className={styles.num}>{String(n + 1).padStart(2, '0')}</span> {t(SCENES[n].label)}
    </p>
  );
}

/** The same four sounds the 3D scene raises, as real text: one verdict per sound. */
function ThinkSample() {
  const { t } = useT();
  const sounds = [
    { sym: '/θ/', verdict: 'miss', icon: 'cross', text: t('verdict.said', { phone: '/s/' }) },
    { sym: '/ɪ/', verdict: 'good', icon: 'check', text: t('verdict.good') },
    { sym: '/ŋ/', verdict: 'good', icon: 'check', text: t('verdict.good') },
    { sym: '/k/', verdict: 'good', icon: 'check', text: t('verdict.good') },
  ] as const;
  return (
    <figure className={styles.sample} aria-label={t('landing.see.sampleLabel')}>
      <figcaption className={styles.sampleHead}>
        <span lang="en" className={styles.sampleWord}>
          think
        </span>
        <span className={styles.tag}>{t('landing.see.example')}</span>
      </figcaption>
      <ul className={styles.sounds}>
        {sounds.map((x) => (
          <li key={x.sym} className={`${styles.sound} v-${x.verdict}`} data-verdict={x.verdict}>
            <span className={styles.sym} lang="en">
              {x.sym}
            </span>
            <span className={styles.verdict}>
              <Icon name={x.icon} /> {x.text}
            </span>
          </li>
        ))}
      </ul>
    </figure>
  );
}

/** The tip card for the learner's language (an example, labelled as one). */
function TipCard() {
  const { t, locale } = useT();
  return (
    <figure className={styles.tipCard}>
      <figcaption className={styles.tipTitle}>
        <Icon name="coach" /> {t(locale === 'ja' ? 'landing.hero.chip' : 'landing.hero.chipAny')}
      </figcaption>
      <p>{t('landing.feature.tip')}</p>
    </figure>
  );
}

/** Which scene holds the reading line (40% down the viewport). */
function useActiveScene(): number {
  const [active, setActive] = useState(0);
  useEffect(() => {
    let raf = 0;
    const update = () => {
      raf = 0;
      const line = window.innerHeight * 0.4;
      let i = 0;
      SCENES.forEach((sc, k) => {
        const el = document.getElementById(sc.id);
        if (el && el.getBoundingClientRect().top <= line) i = k;
      });
      setActive(i);
    };
    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(update);
    };
    update();
    window.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', onScroll);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('scroll', onScroll);
      window.removeEventListener('resize', onScroll);
    };
  }, []);
  return active;
}

/**
 * Optional settling: when scrolling has stopped for a moment just past or just short of a scene's
 * start (within 8% of the viewport), ease the scene into place. Never under reduced motion, never
 * after keyboard scrolling, find-in-page or a link, and any new input cancels it. A reader who
 * stops mid-scene on purpose is far from a boundary and is left alone.
 */
function useIdleSettle() {
  useEffect(() => {
    if (prefersReducedMotion()) return;
    let timer = 0;
    let pointerScroll = false;
    const markPointer = () => {
      pointerScroll = true;
    };
    const markOther = () => {
      pointerScroll = false;
      window.clearTimeout(timer);
    };
    const onScroll = () => {
      window.clearTimeout(timer);
      if (!pointerScroll) return;
      timer = window.setTimeout(() => {
        const vh = window.innerHeight;
        const tops = SCENES.map((sc) => document.getElementById(sc.id)?.getBoundingClientRect().top ?? Infinity);
        const near = tops.reduce((best, top) => (Math.abs(top) < Math.abs(best) ? top : best), Infinity);
        if (Math.abs(near) > 2 && Math.abs(near) < vh * 0.08) window.scrollBy({ top: near, behavior: 'smooth' });
        pointerScroll = false;
      }, 900);
    };
    window.addEventListener('wheel', markPointer, { passive: true });
    window.addEventListener('touchmove', markPointer, { passive: true });
    window.addEventListener('keydown', markOther);
    window.addEventListener('pointerdown', markOther);
    window.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('wheel', markPointer);
      window.removeEventListener('touchmove', markPointer);
      window.removeEventListener('keydown', markOther);
      window.removeEventListener('pointerdown', markOther);
      window.removeEventListener('scroll', onScroll);
    };
  }, []);
}

/** Right-edge index: one numbered link per scene, the current one marked. */
function SceneIndex({ active }: { active: number }) {
  const { t } = useT();
  return (
    <nav className={styles.index} aria-label={t('landing.index.label')}>
      <ol>
        {SCENES.map((sc, i) => (
          <li key={sc.id}>
            <a href={`#${sc.id}`} aria-current={i === active ? 'location' : undefined}>
              <span className={styles.indexLabel}>{t(sc.label)}</span>
              <span className={styles.indexNum}>{String(i + 1).padStart(2, '0')}</span>
            </a>
          </li>
        ))}
      </ol>
    </nav>
  );
}

export function Landing() {
  const { t } = useT();
  const active = useActiveScene();
  useIdleSettle();
  return (
    // The page transition only animates a boundary with no DOM node above it, so the header (a
    // shared element), the stage and the page body are siblings here.
    <>
      <a className="skip-link" href="#main">
        {t('shell.skip')}
      </a>
      <SiteHeader link="login" tone="stage" />
      <LandingStage sceneSelector="[data-scene]" />
      <PageTransition>
        <div className={`theme-stage ${styles.page}`} data-landing="">
          <main id="main" tabIndex={-1} className={styles.main}>
            <section id="speak" data-scene="" className={`${styles.scene} ${styles.hero}`} aria-labelledby="landing-hero-h">
              <div className={styles.copy}>
                <Eyebrow n={0} />
                <h1 id="landing-hero-h" className={styles.title}>
                  {t('landing.hero.title')}
                </h1>
                <p className={styles.lead}>{t('landing.hero.sub')}</p>
                <div className={styles.actions}>
                  <StartLink to="/signup">{t('landing.hero.cta')}</StartLink>
                  <QuietLink to="/login" variant="hero">
                    {t('landing.hero.login')}
                  </QuietLink>
                </div>
              </div>
              <p className={styles.fig}>{t('landing.hero.caption')}</p>
              <a className={styles.scrollHint} href="#listen">
                {t('landing.hero.scroll')} <Icon name="arrow" />
              </a>
            </section>

            <section id="listen" data-scene="" className={styles.scene} aria-labelledby="landing-listen-h">
              <div className={styles.copy}>
                <Eyebrow n={1} />
                <h2 id="landing-listen-h">{t('landing.listen.title')}</h2>
                <p className={styles.lead}>{t('landing.listen.body')}</p>
              </div>
            </section>

            <section id="see" data-scene="" className={styles.scene} aria-labelledby="landing-see-h">
              <div className={styles.copy}>
                <Eyebrow n={2} />
                <h2 id="landing-see-h">{t('landing.see.title')}</h2>
                <p className={styles.lead}>{t('landing.see.body')}</p>
                <ThinkSample />
              </div>
            </section>

            <section id="tip" data-scene="" className={styles.scene} aria-labelledby="landing-feature-h">
              <div className={styles.copy}>
                <Eyebrow n={3} />
                <h2 id="landing-feature-h">{t('landing.feature.title')}</h2>
                <p className={styles.lead}>{t('landing.feature.lead')}</p>
                <TipCard />
                <p className={styles.muted}>{t('landing.feature.more')}</p>
              </div>
            </section>

            <section id="practice" data-scene="" className={`${styles.scene} ${styles.end}`} aria-labelledby="landing-how-h">
              <div className={`${styles.copy} ${styles.wide}`}>
                <Eyebrow n={4} />
                <h2 id="landing-how-h">{t('landing.how.title')}</h2>
                <HowItWorks />
              </div>
            </section>

            <section id="start" data-scene="" className={`${styles.scene} ${styles.final}`} aria-labelledby="landing-final-h">
              <div className={styles.copy}>
                <Eyebrow n={5} />
                <h2 id="landing-final-h">{t('landing.final.title')}</h2>
                <p className={styles.lead}>{t('landing.final.body')}</p>
                <div className={styles.actions}>
                  <StartLink to="/signup" size="regular">
                    {t('landing.final.cta')}
                  </StartLink>
                </div>
                <p className={styles.trust}>
                  {t('landing.trust.text')} <Link to="/legal/privacy">{t('landing.trust.link')}</Link>
                </p>
              </div>
            </section>
          </main>

          <SceneIndex active={active} />

          <footer className={styles.footer}>
            <div className={styles.footInner}>
              <p className={styles.tagline}>{t('landing.footer.tagline')}</p>
              <nav aria-label={t('landing.footer.label')}>
                <ul className={styles.footLinks}>
                  <li>
                    <Link to="/pricing">{t('landing.footer.pricing')}</Link>
                  </li>
                  <li>
                    <Link to="/offline">{t('offline.link')}</Link>
                  </li>
                  <li>
                    <Link to="/legal/privacy">{t('legal.privacy')}</Link>
                  </li>
                  <li>
                    <Link to="/legal/terms">{t('legal.terms')}</Link>
                  </li>
                </ul>
              </nav>
            </div>
          </footer>
        </div>
      </PageTransition>
    </>
  );
}
