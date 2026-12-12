import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { ErrorNotice, Steps } from '../components/ui';
import { useOnboarding } from './OnboardingContext';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { meterLevel, micQuality, peak, rms, type MicQuality } from '../recorder/level';
import { micErrorCode, type RecorderErrorCode } from '../recorder/recorder';
import { Icon, type IconName } from '../components/Icon';
import { looksLikeSpeech, peakDominance } from './speechCheck';

const HINTS: Record<MicQuality, { icon: IconName; readonly text: string; tone: string }> = {
  waiting: { icon: 'ellipsis', get text() { return t('onboarding.mic.waiting'); }, tone: 'v-unsure' },
  silent: { icon: 'cross', get text() { return t('onboarding.mic.silent'); }, tone: 'v-miss' },
  quiet: { icon: 'approx', get text() { return t('onboarding.mic.quiet'); }, tone: 'v-close' },
  noisy: { icon: 'approx', get text() { return t('onboarding.mic.noisy'); }, tone: 'v-close' },
  clipping: { icon: 'approx', get text() { return t('onboarding.mic.clipping'); }, tone: 'v-close' },
  good: { icon: 'check', get text() { return t('onboarding.mic.good'); }, tone: 'v-good' },
};

const NOT_VOICE_HINT = { icon: 'ellipsis' as IconName, get text() { return t('onboarding.mic.sayPhrase'); }, tone: 'v-unsure' };

import { MIC_CHECKED_KEY } from './micChecked';
export { MIC_CHECKED_KEY };

type Phase = { kind: 'idle' } | { kind: 'requesting' } | { kind: 'live' } | { kind: 'error'; code: RecorderErrorCode };

export function MicCheckStep() {
  const nav = useNavigate();
  useT();
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });
  const [level, setLevel] = useState(0);
  const [quality, setQuality] = useState<MicQuality>('waiting');
  const [passed, setPassed] = useState(false);
  const [heardVoice, setHeardVoice] = useState(false);
  const cleanup = useRef<() => void>(() => undefined);

  const { setFinishing } = useOnboarding();
  useEffect(() => setFinishing(false), [setFinishing]);
  useEffect(() => () => cleanup.current(), []);

  async function start() {
    cleanup.current();
    setPassed(false);
    setHeardVoice(false);
    setQuality('waiting');
    if (!navigator.mediaDevices?.getUserMedia) {
      setPhase({ kind: 'error', code: 'mic_not_supported' });
      return;
    }
    setPhase({ kind: 'requesting' });
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true } });
    } catch (e) {
      setPhase({ kind: 'error', code: micErrorCode(e) });
      return;
    }
    const ctx = new AudioContext();
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 2048;
    ctx.createMediaStreamSource(stream).connect(analyser);
    const buf = new Float32Array(analyser.fftSize);
    const rmsHist: number[] = [];
    const peakHist: number[] = [];
    const domHist: number[] = [];
    const spectrum = new Float32Array(analyser.frequencyBinCount);
    const timer = window.setInterval(() => {
      analyser.getFloatTimeDomainData(buf);
      const r = rms(buf);
      rmsHist.push(r);
      peakHist.push(peak(buf));
      analyser.getFloatFrequencyData(spectrum);
      domHist.push(peakDominance(spectrum, ctx.sampleRate, analyser.fftSize));
      if (rmsHist.length > 30) {
        rmsHist.shift();
        peakHist.shift();
        domHist.shift();
      }
      setLevel(meterLevel(r));
      const q = micQuality(rmsHist, peakHist);
      setQuality(q);
      // Level alone is not enough: a beep is loud and clean but is not a voice.
      const voice = looksLikeSpeech(rmsHist, domHist);
      setHeardVoice(voice);
      if (q === 'good' && voice) setPassed(true);
    }, 100);
    cleanup.current = () => {
      window.clearInterval(timer);
      stream.getTracks().forEach((t) => t.stop());
      void ctx.close();
      cleanup.current = () => undefined;
    };
    setPhase({ kind: 'live' });
  }

  function finish() {
    cleanup.current();
    try {
      localStorage.setItem(MIC_CHECKED_KEY, '1');
    } catch {
      // ignore
    }
    nav('/today');
  }

  // Loud enough but not voice-like yet (a beep, a hum, a steady noise): keep asking for the phrase.
  const hint = quality === 'good' && !passed && !heardVoice ? NOT_VOICE_HINT : HINTS[quality];
  // The English phrase stays in English inside the translated sentence.
  const [leadBefore, leadAfter = ''] = t('onboarding.mic.lead', { phrase: '\u0000' }).split('\u0000');
  const pct = Math.round(level * 100);

  return (
    <section aria-labelledby="mic-h">
      <Steps current={4} total={4} />
      <h1 id="mic-h">{t('onboarding.mic.title')}</h1>
      <p className="lead">
        {leadBefore}
        <strong lang="en">&ldquo;Hello, nice to meet you.&rdquo;</strong>
        {leadAfter}
      </p>
      {phase.kind === 'idle' || phase.kind === 'requesting' ? (
        <div className="card">
          <p style={{ marginTop: 0 }}>{t('onboarding.mic.intro')}</p>
          <button type="button" className="btn primary" onClick={start} disabled={phase.kind === 'requesting'}>
            {phase.kind === 'requesting' ? t('onboarding.mic.waitingPermission') : t('onboarding.mic.start')}
          </button>
        </div>
      ) : null}
      {phase.kind === 'error' ? <ErrorNotice code={phase.code} onRetry={start} retryLabel={t('common.tryAgain')} /> : null}
      {phase.kind === 'live' ? (
        <div className="card">
          <div className="row spread">
            <strong id="mic-level-l">{t('onboarding.mic.level')}</strong>
            <span className={`badge ${hint.tone}`} aria-live="polite" data-quality={quality}>
              <Icon name={hint.icon} /> {hint.text}
            </span>
          </div>
          <div
            className="meter"
            style={{ marginTop: 12 }}
            role="meter"
            aria-labelledby="mic-level-l"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={pct}
          >
            <i style={{ width: `${pct}%`, background: quality === 'clipping' ? 'var(--color-verdict-close)' : undefined }} />
          </div>
        </div>
      ) : null}
      {/* One primary action at a time: Skip until the check passes, then Start practicing (no disabled button). */}
      <div className="actions">
        {passed ? (
          <button type="button" className="btn primary" onClick={finish}>
            {t('onboarding.mic.startPracticing')}
          </button>
        ) : (
          <button type="button" className="btn" onClick={finish}>
            {t('onboarding.mic.skip')}
          </button>
        )}
      </div>
      {!passed ? <p className="muted">{t('onboarding.mic.continueHint')}</p> : null}
    </section>
  );
}
