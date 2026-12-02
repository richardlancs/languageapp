import { Link } from 'react-router';
import { Icon } from '../components/Icon';
import { PageTransition } from '../components/transitions';
import { useT } from '../i18n/useT';
import { StartLink } from './AuthLinks';
import { HowItWorks } from './HowItWorks';
import { LandingHero } from './LandingHero';
import { SiteHeader } from './SiteHeader';
import styles from './Landing.module.css';

/** A small, faithful slice of the real result: one word, three sounds, one verdict each. */
function SampleResult() {
  const { t, locale } = useT();
  const sounds = [
    { symbol: '/r/', verdict: 'miss', icon: 'cross', text: t('verdict.said', { phone: 'L' }) },
    { symbol: '/aɪ/', verdict: 'good', icon: 'check', text: t('verdict.good') },
    { symbol: '/t/', verdict: 'good', icon: 'check', text: t('verdict.good') },
  ] as const;
  return (
    <figure className={styles.sample} aria-label={t('landing.feature.sampleLabel', { word: 'right' })}>
      <p className={styles.sampleWord} lang="en">
        right
      </p>
      <ul className={styles.sounds}>
        {sounds.map((s) => (
          <li key={s.symbol} className={`${styles.sound} v-${s.verdict}`}>
            <span className={styles.symbol} lang="en">
              {s.symbol}
            </span>
            <span className={styles.verdict}>
              <Icon name={s.icon} /> {s.text}
            </span>
          </li>
        ))}
      </ul>
      <div className={styles.tip}>
        <p className={styles.tipTitle}>
          <Icon name="coach" /> {t(locale === 'ja' ? 'landing.hero.chip' : 'landing.hero.chipAny')}
        </p>
        <p>{t('landing.feature.tip')}</p>
      </div>
    </figure>
  );
}

export function Landing() {
  const { t } = useT();
  return (
    // The page transition only animates a boundary with no DOM node above it, so the header (a
    // shared element) and the page body are siblings here.
    <>
      <a className="skip-link" href="#main">
        {t('shell.skip')}
      </a>
      <SiteHeader link="login" />
      <PageTransition>
        <div className={styles.page}>
          <main id="main" tabIndex={-1} className={styles.main}>
            <LandingHero />

            <section className={`${styles.section} ${styles.reveal}`} aria-labelledby="landing-feature-h">
              <div className={`${styles.wrap} ${styles.feature}`}>
                <div className={styles.featureText}>
                  <h2 id="landing-feature-h">{t('landing.feature.title')}</h2>
                  <p>{t('landing.feature.lead')}</p>
                  <p className={styles.muted}>{t('landing.feature.more')}</p>
                </div>
                <SampleResult />
              </div>
            </section>

            <section className={`${styles.section} ${styles.alt}`} aria-labelledby="landing-how-h">
              <div className={styles.wrap}>
                <h2 id="landing-how-h">{t('landing.how.title')}</h2>
                <HowItWorks />
              </div>
            </section>

            <section className={`${styles.section} ${styles.reveal}`} aria-labelledby="landing-final-h">
              <div className={`${styles.wrap} ${styles.final}`}>
                <h2 id="landing-final-h">{t('landing.final.title')}</h2>
                <p>{t('landing.final.body')}</p>
                <StartLink to="/signup" size="regular">
                  {t('landing.final.cta')}
                </StartLink>
                <p className={styles.trust}>
                  {t('landing.trust.text')} <Link to="/legal/privacy">{t('landing.trust.link')}</Link>
                </p>
              </div>
            </section>
          </main>

          <footer className={styles.footer}>
            <div className={styles.wrap}>
              <p className={styles.tagline}>
                {t('landing.footer.tagline')}
              </p>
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
