import { FLAME_INNER, FLAME_OUTER } from '../streak/flamePaths';

/**
 * One icon set for the whole app (P5-UX-1): 24 × 24 grid, 2 px round strokes, `currentColor`.
 * Replaces emoji and text glyphs, which render differently per platform and shift the baseline
 * in CJK fallback fonts. Icons are decorative: the text next to them carries the meaning, so
 * they are always `aria-hidden`.
 */
const PATHS = {
  check: <path d="M5 12.5l4.5 4.5L19 7.5" />,
  cross: <path d="M6.5 6.5l11 11M17.5 6.5l-11 11" />,
  approx: <path d="M5 9.5c2.3-2 4.7 2 7 0s4.7-2 7 0M5 15c2.3-2 4.7 2 7 0s4.7-2 7 0" />,
  dash: <path d="M6 12h12" />,
  question: (
    <>
      <path d="M9.2 9a3 3 0 1 1 4.3 2.7c-.9.4-1.5 1.1-1.5 2.1v.7" />
      <path d="M12 18h.01" />
    </>
  ),
  ellipsis: <path d="M6 12h.01M12 12h.01M18 12h.01" />,
  play: <path d="M8 5.5v13l10.5-6.5z" fill="currentColor" />,
  slow: (
    <>
      <path d="M4.5 16a7.5 7.5 0 0 1 15 0" />
      <path d="M12 16l-3.5-4.5" />
    </>
  ),
  coach: <path d="M5 6.5h14v9H11l-4 3v-3H5z" />,
  streak: (
    <>
      <path d={FLAME_OUTER} />
      <path d={FLAME_INNER} fill="currentColor" stroke="none" />
    </>
  ),
  record: <circle cx="12" cy="12" r="6" fill="currentColor" stroke="none" />,
  stop: <rect x="7" y="7" width="10" height="10" rx="2" fill="currentColor" stroke="none" />,
  close: <path d="M7 7l10 10M17 7L7 17" />,
  'trend-up': <path d="M5 16l5-5 3 3 6-6M14 8h5v5" />,
  'trend-flat': <path d="M5 12h14M15 8l4 4-4 4" />,
  'trend-down': <path d="M5 8l5 5 3-3 6 6M14 16h5v-5" />,
  swap: <path d="M7 9h12l-3-3M17 15H5l3 3" />,
  target: (
    <>
      <circle cx="12" cy="12" r="7" />
      <circle cx="12" cy="12" r="2.5" />
    </>
  ),
  repeat: <path d="M17 4.5l2.5 2.5L17 9.5M19.5 7H8a3.5 3.5 0 0 0-3.5 3.5M7 19.5L4.5 17 7 14.5M4.5 17H16a3.5 3.5 0 0 0 3.5-3.5" />,
  up: <path d="M12 19V5M6.5 10.5L12 5l5.5 5.5" />,
  retry: <path d="M5 12a7 7 0 1 0 2-4.9M5 4.5V8h3.5" />,
  compass: (
    <>
      <circle cx="12" cy="12" r="8" />
      <path d="M14.8 9.2l-1.7 3.9-3.9 1.7 1.7-3.9z" />
    </>
  ),
  explore: <path d="M12 4v4M12 16v4M4 12h4M16 12h4" />,
  'stress-main': <path d="M12 6l6 11H6z" fill="currentColor" />,
  dot: <circle cx="12" cy="12" r="4" fill="currentColor" stroke="none" />,
  lock: (
    <>
      <rect x="5.5" y="10.5" width="13" height="9.5" rx="2.5" />
      <path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5" />
    </>
  ),
  mic: (
    <>
      <rect x="9" y="3.5" width="6" height="11" rx="3" />
      <path d="M6 11.5a6 6 0 0 0 12 0M12 17.5v3" />
    </>
  ),
  ear: <path d="M8 9.5a4.5 4.5 0 1 1 9 0c0 2.6-2.5 3.6-3 5.6-.4 1.8-1.5 3.4-3.5 3.4M10.5 9.5a2 2 0 0 1 4 0" />,
  path: (
    <>
      <circle cx="6.5" cy="6.5" r="2.5" />
      <circle cx="17.5" cy="17.5" r="2.5" />
      <path d="M9 6.5h6a3 3 0 0 1 0 6H9a3 3 0 0 0 0 6h6" />
    </>
  ),
  sparkle: <path d="M12 3.5l1.8 6.7 6.7 1.8-6.7 1.8-1.8 6.7-1.8-6.7L3.5 12l6.7-1.8z" />,
  chevron: <path d="M9.5 6l6 6-6 6" />,
  back: <path d="M14.5 6l-6 6 6 6" />,
  search: <path d="M10.5 17a6.5 6.5 0 1 1 0-13 6.5 6.5 0 0 1 0 13zM15.2 15.2L20 20" />,
  learn: <path d="M4.5 6.5c2.8-1.3 5.3-1.3 7.5 0v12c-2.2-1.3-4.7-1.3-7.5 0zM19.5 6.5c-2.8-1.3-5.3-1.3-7.5 0v12c2.2-1.3 4.7-1.3 7.5 0z" />,
  bars: <path d="M6 14v4M10 9v9M14 5v13M18 11v7" />,
  sidebar: <path d="M4.5 5.5h15v13h-15zM9.5 5.5v13" />,
  keyboard: <path d="M3.5 7h17v10h-17zM7 10.5h.01M10.5 10.5h.01M14 10.5h.01M17.5 10.5h.01M8 14h8" />,
  settings: <path d="M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4" />,
  arrow: <path d="M5 12h14M13.5 6.5L19 12l-5.5 5.5" />,
  sun: <path d="M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6L7 7M17 17l1.4 1.4M5.6 18.4L7 17M17 7l1.4-1.4" />,
  home: <path d="M4.5 10.5L12 4l7.5 6.5V19a1 1 0 0 1-1 1h-4v-5.5h-5V20h-4a1 1 0 0 1-1-1z" />,
  user: (
    <>
      <circle cx="12" cy="8.5" r="3.75" />
      <path d="M4.75 20a7.25 7.25 0 0 1 14.5 0" />
    </>
  ),
} as const;

export type IconName = keyof typeof PATHS;

export function Icon({ name, className }: { name: IconName; className?: string }) {
  return (
    <svg
      className={className ? `icon ${className}` : 'icon'}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      data-icon={name}
    >
      {PATHS[name]}
    </svg>
  );
}
