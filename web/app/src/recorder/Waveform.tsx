import { useEffect, useRef } from 'react';

/** Live waveform of the microphone while recording. Decorative: the timer and button carry the meaning. */
export function Waveform({ analyser, active }: { analyser: AnalyserNode | null; active: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas || !analyser || !active) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const buf = new Float32Array(analyser.fftSize);
    const color = getComputedStyle(canvas).color;
    let raf = 0;
    const draw = () => {
      const { width, height } = canvas;
      analyser.getFloatTimeDomainData(buf);
      ctx.clearRect(0, 0, width, height);
      ctx.strokeStyle = color;
      ctx.lineWidth = 2 * (window.devicePixelRatio || 1);
      ctx.beginPath();
      const step = buf.length / width;
      for (let x = 0; x < width; x++) {
        const v = buf[Math.floor(x * step)] ?? 0;
        const y = height / 2 + v * (height / 2) * 0.95;
        if (x === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.stroke();
      raf = requestAnimationFrame(draw);
    };
    const resize = () => {
      const dpr = window.devicePixelRatio || 1;
      canvas.width = Math.max(1, Math.floor(canvas.clientWidth * dpr));
      canvas.height = Math.max(1, Math.floor(canvas.clientHeight * dpr));
    };
    resize();
    draw();
    window.addEventListener('resize', resize);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('resize', resize);
    };
  }, [analyser, active]);
  return (
    <canvas
      ref={ref}
      aria-hidden="true"
      style={{ width: '100%', height: 56, display: 'block', color: 'var(--color-primary)', visibility: active ? 'visible' : 'hidden' }}
    />
  );
}
