import { useEffect, useRef, useState } from 'react';
import { MARK_SHAPE } from '../../components/Mark';
import s from './LandingStage.module.css';

/** Story position from native scroll: index of the scene at the reading line + progress through it (0..6). */
export function storyFromScroll(tops: number[], y: number): number {
  if (!tops.length) return 0;
  if (y <= tops[0]) return 0;
  for (let i = 0; i < tops.length; i++) {
    const next = tops[i + 1] ?? tops[i] + (tops[i] - (tops[i - 1] ?? 0) || 1);
    if (y < next) return i + (y - tops[i]) / Math.max(1, next - tops[i]);
  }
  return tops.length;
}

function hasWebGL2(): boolean {
  try {
    const c = document.createElement('canvas');
    const gl = c.getContext('webgl2');
    gl?.getExtension('WEBGL_lose_context')?.loseContext();
    return !!gl;
  } catch {
    return false;
  }
}

type Connection = { saveData?: boolean };

/**
 * The landing page's fixed backdrop. A static poster (the four sound blocks standing as the mark)
 * is always drawn first, so the page is complete without WebGL, with Save-Data, or before the
 * scene loads. Where WebGL2 is available the three.js scene is imported after first paint and
 * fades in over the poster once its first frame is drawn. Purely decorative: aria-hidden.
 */
export function LandingStage({ sceneSelector }: { sceneSelector: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const saveData = (navigator as Navigator & { connection?: Connection }).connection?.saveData === true;
    // Reduced motion: the camera follows scroll, which is motion; the still poster and the text tell the same story.
    const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    if (saveData || reduced) return;

    let tops: number[] = [];
    const measure = () => {
      tops = [...document.querySelectorAll<HTMLElement>(sceneSelector)].map((n) => n.getBoundingClientRect().top + window.scrollY);
    };
    measure();
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
    ro?.observe(document.body);
    // The reading line sits 40% down the viewport: a scene starts as its heading reaches it.
    const getStory = () => storyFromScroll(tops, window.scrollY + window.innerHeight * 0.4);

    const lite = window.matchMedia?.('(max-width: 759px)').matches || (navigator.hardwareConcurrency ?? 8) <= 4;

    let disposed = false;
    let dispose: (() => void) | undefined;
    // After first paint and idle time, so the 3D code never competes with the text for LCP.
    const idle = window.requestIdleCallback ?? ((cb: () => void) => window.setTimeout(cb, 200));
    const cancelIdle = window.cancelIdleCallback ?? window.clearTimeout;
    const handle = idle(() => {
      if (disposed || !hasWebGL2()) return;
      import('./soundSculpture')
        .then(({ createSculpture }) => {
          if (disposed) return;
          try {
            dispose = createSculpture({
              canvas: el,
              getStory,
              reducedMotion: false,
              lite,
              onReady: () => {
                setReady(true);
                // Lets page copy that describes the 3D scene (the "Illustration" caption) show only with it.
                document.documentElement.dataset.stage = '3d';
              },
              onLost: () => {
                setReady(false);
                delete document.documentElement.dataset.stage;
              },
            }).dispose;
          } catch {
            // A context that fails to start leaves the poster in place.
          }
        })
        .catch(() => undefined); // the chunk failed to load: the poster stays
    });
    return () => {
      disposed = true;
      cancelIdle(handle as number);
      ro?.disconnect();
      dispose?.();
      delete document.documentElement.dataset.stage;
    };
  }, [sceneSelector]);

  return (
    <div className={s.stage} data-ready={ready ? 'true' : 'false'} aria-hidden="true">
      <svg className={s.poster} viewBox="0 0 400 300" preserveAspectRatio="xMidYMid meet">
        <defs>
          <linearGradient id="cs-face" x1="0" y1="0" x2="1" y2="1">
            <stop offset="0" stopColor="var(--color-stage-text)" stopOpacity="0.95" />
            <stop offset="1" stopColor="var(--color-stage-muted)" stopOpacity="0.85" />
          </linearGradient>
          <radialGradient id="cs-floor" cx="0.5" cy="0.5" r="0.5">
            <stop offset="0" stopColor="var(--color-stage-signal)" stopOpacity="0.14" />
            <stop offset="1" stopColor="var(--color-stage-signal)" stopOpacity="0" />
          </radialGradient>
        </defs>
        <ellipse cx="200" cy="236" rx="150" ry="26" fill="url(#cs-floor)" />
        {MARK_SHAPE.map((h, i) => {
          const H = 150 * h;
          const x = 122 + i * 42;
          return (
            <rect
              key={i}
              x={x}
              y={232 - H}
              width="30"
              height={H}
              rx="7"
              fill={i === 2 ? 'var(--color-stage-signal)' : 'url(#cs-face)'}
            />
          );
        })}
      </svg>
      <canvas ref={canvas} className={s.canvas} />
    </div>
  );
}
