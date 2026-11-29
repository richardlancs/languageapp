import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { Icon } from '../components/Icon';
import { prefersReducedMotion } from '../components/transitions';
import { useT } from '../i18n/useT';
import rs from '../results/Results.module.css';
import s from './HowItWorks.module.css';

/** Bar heights of the recorded take, a short word with a stressed middle (percent of the row). */
const WAVE = [18, 30, 46, 62, 80, 94, 100, 86, 70, 82, 64, 48, 56, 40, 28, 20, 14];

/** Step 1: the record button and the take it just heard. */
function SayIt() {
  return (
    <div className={s.say}>
      <span className={s.mic}>
        <Icon name="record" />
      </span>
      <span className={s.wave}>
        {WAVE.map((h, i) => (
          <i key={i} style={{ '--h': `${h}%`, '--i': i } as CSSProperties} />
        ))}
      </span>
      <span className={s.time}>0:03</span>
    </div>
  );
}

/** Step 2: the word and one chip per sound, as on the result screen: different, almost, clear. */
function SeeSounds() {
  const { t } = useT();
  const sounds = [
    { sym: 'r', verdict: 'miss', icon: 'cross', text: t('verdict.said', { phone: 'l' }) },
    { sym: 'aɪ', verdict: 'close', icon: 'approx', text: t('verdict.close') },
    { sym: 't', verdict: 'good', icon: 'check', text: t('verdict.good') },
  ] as const;
  return (
    <div className={s.see}>
      <span className={`${rs.word} ${s.word}`} data-verdict="miss" lang="en">
        {t('landing.phone.word')}
      </span>
      <span className={s.chips}>
        {sounds.map((x) => (
          <span key={x.sym} className={`${rs.chip} ${s.chip} v-${x.verdict}`} data-verdict={x.verdict}>
            <span className={rs.sym} lang="en">
              {x.sym}
            </span>
            <small>
              <Icon name={x.icon} /> {x.text}
            </small>
          </span>
        ))}
      </span>
    </div>
  );
}

/** Step 3: the tip card for the learner's language. */
function PracticeTip() {
  const { t } = useT();
  return (
    <div className={s.tip}>
      <span className={s.tipIcon}>
        <Icon name="coach" />
      </span>
      <span>
        <span className={s.tipTitle}>{t('landing.hero.chip')}</span>
        <span className={s.tipText}>{t('landing.phone.tip')}</span>
      </span>
    </div>
  );
}

type Reveal = 'static' | 'armed' | 'shown';

/**
 * The three steps fade up one after another the first time the list scrolls into view. Without
 * IntersectionObserver, under reduced motion, or when the list is already on screen, they are
 * simply there.
 */
function useRevealOnce() {
  const ref = useRef<HTMLOListElement>(null);
  const [state, setState] = useState<Reveal>('static');
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof IntersectionObserver === 'undefined' || prefersReducedMotion()) return;
    if (el.getBoundingClientRect().top < window.innerHeight * 0.9) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setState('shown');
          io.disconnect();
        }
      },
      { rootMargin: '0px 0px -15% 0px' },
    );
    // Hide only once we know the reveal will run.
    const raf = requestAnimationFrame(() => {
      setState('armed');
      io.observe(el);
    });
    return () => {
      cancelAnimationFrame(raf);
      io.disconnect();
    };
  }, []);
  return [ref, state] as const;
}

export function HowItWorks() {
  const { t } = useT();
  const [ref, reveal] = useRevealOnce();
  const steps = [
    { n: 1, art: <SayIt /> },
    { n: 2, art: <SeeSounds /> },
    { n: 3, art: <PracticeTip /> },
  ];
  return (
    <ol ref={ref} className={s.steps} data-reveal={reveal}>
      {steps.map(({ n, art }, i) => (
        <li key={n} className={s.step} style={{ '--i': i } as CSSProperties}>
          <div className={s.art} aria-hidden="true">
            {art}
          </div>
          <h3 className={s.title}>
            <span className={s.num} aria-hidden="true">
              {n}
            </span>
            {t(`landing.how.step${n}.title`)}
          </h3>
          <p className={s.body}>{t(`landing.how.step${n}.body`)}</p>
        </li>
      ))}
    </ol>
  );
}
