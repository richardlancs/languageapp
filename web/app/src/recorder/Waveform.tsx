import { useEffect, useRef } from 'react';

const BAR = 3;
const GAP = 3;
const FRAME_MS = 50;
/** RMS above this counts as voice for colouring (the recorder's own speech detection decides auto-stop). */
const VOICE_RMS = 0.02;

/**
 * Live input level while recording, as a rolling row of bars (one per 50 ms, newest on the right):
 * real microphone data from the analyser, never a canned animation. Voiced frames are drawn in ink,
 * quiet frames as short muted ticks, so pauses are visible. Idle: a flat dotted baseline that keeps
 * the slot's height (no layout shift). Decorative: the timer, button and status text carry meaning.
 */
export function Waveform({ analyser, active }: { analyser: AnalyserNode | null; active: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = window.devicePixelRatio || 1;
    const styles = getComputedStyle(canvas);
    const ink = styles.color;
    const quiet = styles.getPropertyValue('--quiet').trim() || styles.color;
    const history: number[] = [];
    let raf = 0;
    let last = 0;
    const buf = analyser ? new Float32Array(analyser.fftSize) : null;
    const resize = () => {
      canvas.width = Math.max(1, Math.floor(canvas.clientWidth * dpr));
      canvas.height = Math.max(1, Math.floor(canvas.clientHeight * dpr));
    };
    const draw = () => {
      const { width, height } = canvas;
      const n = Math.floor(width / ((BAR + GAP) * dpr));
      ctx.clearRect(0, 0, width, height);
      for (let i = 0; i < n; i++) {
        const v = history[history.length - n + i];
        const x = i * (BAR + GAP) * dpr;
        if (v === undefined) {
          ctx.fillStyle = quiet;
          ctx.fillRect(x, height / 2 - dpr, BAR * dpr, 2 * dpr);
          continue;
        }
        const voiced = v > VOICE_RMS;
        const h = Math.max(2 * dpr, Math.min(1, Math.sqrt(v) * 2.2) * height);
        ctx.fillStyle = voiced ? ink : quiet;
        ctx.beginPath();
        // roundRect is missing before Safari 16 / Firefox 112: square bars there.
        if (ctx.roundRect) ctx.roundRect(x, (height - h) / 2, BAR * dpr, h, (BAR * dpr) / 2);
        else ctx.rect(x, (height - h) / 2, BAR * dpr, h);
        ctx.fill();
      }
    };
    const tick = (now: number) => {
      if (analyser && buf && now - last >= FRAME_MS) {
        last = now;
        analyser.getFloatTimeDomainData(buf);
        let sum = 0;
        for (const s of buf) sum += s * s;
        history.push(Math.sqrt(sum / buf.length));
        if (history.length > 400) history.splice(0, history.length - 400);
      }
      draw();
      raf = requestAnimationFrame(tick);
    };
    resize();
    if (active && analyser) raf = requestAnimationFrame(tick);
    else draw();
    const onResize = () => {
      resize();
      draw();
    };
    window.addEventListener('resize', onResize);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('resize', onResize);
    };
  }, [analyser, active]);
  return (
    <canvas
      ref={ref}
      aria-hidden="true"
      data-testid="level-history"
      style={{ width: 'min(100%, 360px)', height: 48, display: 'block', margin: '0 auto', color: 'var(--color-text)', ['--quiet' as string]: 'var(--color-off-track)' }}
    />
  );
}
