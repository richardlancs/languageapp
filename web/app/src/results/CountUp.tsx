import { useEffect, useState } from 'react';

/**
 * Odometer score (P5-UX-6): rolls from the previous take's score to the new one. A first take
 * shows the number at once (the more often something is seen, the less it should move), and so
 * does reduced motion. Digits use tabular figures so the number does not shift as it rolls.
 */
export const COUNT_UP_MS = 500;

function reducedMotion(): boolean {
  return typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
}

export function CountUp({ from, to, className }: { from: number | null; to: number; className?: string }) {
  const animate = from !== null && from !== to && !reducedMotion();
  const [shown, setShown] = useState(from ?? to);
  useEffect(() => {
    if (!animate || from === null) return;
    let raf = 0;
    const t0 = performance.now();
    const step = (now: number) => {
      const k = Math.min(1, (now - t0) / COUNT_UP_MS);
      const eased = 1 - (1 - k) ** 3; // ease-out
      setShown(Math.round(from + (to - from) * eased));
      if (k < 1) raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [animate, from, to]);
  return (
    <span className={className} aria-hidden="true" data-rolling={animate || undefined}>
      {animate ? shown : to}
    </span>
  );
}
