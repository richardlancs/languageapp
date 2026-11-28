import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { ErrorNotice, Steps } from '../components/ui';
import { useOnboarding } from './OnboardingContext';
import { meterLevel, micQuality, peak, rms, type MicQuality } from '../recorder/level';
import { micErrorCode, type RecorderErrorCode } from '../recorder/recorder';

const HINTS: Record<MicQuality, { icon: string; text: string; tone: string }> = {
  waiting: { icon: '…', text: 'Listening. Say the phrase above.', tone: 'v-unsure' },
  silent: { icon: '✗', text: "We can't hear anything. Check the mic isn't muted and the right one is selected.", tone: 'v-miss' },
  quiet: { icon: '≈', text: 'Too quiet. Move closer to the mic or raise your input volume.', tone: 'v-close' },
  noisy: { icon: '≈', text: "It's a bit noisy. Find a quieter spot if you can, or move closer to the mic.", tone: 'v-close' },
  clipping: { icon: '≈', text: 'Too loud. Move the mic a little further away.', tone: 'v-close' },
  good: { icon: '✓', text: 'Sounds good', tone: 'v-good' },
};

export const MIC_CHECKED_KEY = 'cs.micChecked';

type Phase = { kind: 'idle' } | { kind: 'requesting' } | { kind: 'live' } | { kind: 'error'; code: RecorderErrorCode };

export function MicCheckStep() {
  const nav = useNavigate();
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });
  const [level, setLevel] = useState(0);
  const [quality, setQuality] = useState<MicQuality>('waiting');
  const [passed, setPassed] = useState(false);
  const cleanup = useRef<() => void>(() => undefined);

  const { setFinishing } = useOnboarding();
  useEffect(() => setFinishing(false), [setFinishing]);
  useEffect(() => () => cleanup.current(), []);

  async function start() {
    cleanup.current();
    setPassed(false);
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
    const timer = window.setInterval(() => {
      analyser.getFloatTimeDomainData(buf);
      const r = rms(buf);
      rmsHist.push(r);
      peakHist.push(peak(buf));
      if (rmsHist.length > 30) {
        rmsHist.shift();
        peakHist.shift();
      }
      setLevel(meterLevel(r));
      const q = micQuality(rmsHist, peakHist);
      setQuality(q);
      if (q === 'good') setPassed(true);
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
    nav('/practice');
  }

  const hint = HINTS[quality];
  const pct = Math.round(level * 100);

  return (
    <section aria-labelledby="mic-h">
      <Steps current={4} total={4} />
      <h1 id="mic-h">Let&apos;s check your microphone</h1>
      <p className="lead">
        Find a quiet spot and say <strong lang="en">&ldquo;Hello, nice to meet you.&rdquo;</strong>
      </p>
      {phase.kind === 'idle' || phase.kind === 'requesting' ? (
        <div className="card">
          <p style={{ marginTop: 0 }}>Your browser will ask to use the microphone. Choose Allow. Nothing is recorded or sent during this check.</p>
          <button type="button" className="btn primary" onClick={start} disabled={phase.kind === 'requesting'}>
            {phase.kind === 'requesting' ? 'Waiting for permission…' : 'Start mic check'}
          </button>
        </div>
      ) : null}
      {phase.kind === 'error' ? <ErrorNotice code={phase.code} onRetry={start} retryLabel="Try again" /> : null}
      {phase.kind === 'live' ? (
        <div className="card">
          <div className="row spread">
            <strong id="mic-level-l">Level</strong>
            <span className={`badge ${hint.tone}`} aria-live="polite" data-quality={quality}>
              <span aria-hidden="true">{hint.icon}</span> {hint.text}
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
      <div className="actions">
        {!passed ? (
          <button type="button" className="btn" onClick={finish}>
            Skip for now
          </button>
        ) : null}
        <button type="button" className="btn primary" onClick={finish} disabled={!passed} aria-describedby={!passed ? 'mic-continue-hint' : undefined}>
          Start practising
        </button>
      </div>
      {!passed ? (
        <p className="muted" id="mic-continue-hint">
          &ldquo;Start practising&rdquo; turns on once we can hear you clearly.
        </p>
      ) : null}
    </section>
  );
}
