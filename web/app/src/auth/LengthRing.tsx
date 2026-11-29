/**
 * Password length as a ring that closes as you type (P5-UX-7, closure), instead of a "weak /
 * strong" label. Decorative: the hint text next to it states the rule.
 */
export function LengthRing({ length, min }: { length: number; min: number }) {
  const r = 7;
  const c = 2 * Math.PI * r;
  const done = Math.min(1, length / min);
  return (
    <svg className="length-ring" data-complete={done >= 1 || undefined} viewBox="0 0 20 20" width="20" height="20" aria-hidden="true" focusable="false">
      <circle cx="10" cy="10" r={r} fill="none" stroke="var(--color-border)" strokeWidth="3" />
      <circle
        cx="10"
        cy="10"
        r={r}
        fill="none"
        stroke={done >= 1 ? 'var(--color-verdict-good)' : 'var(--color-primary)'}
        strokeWidth="3"
        strokeLinecap="round"
        strokeDasharray={`${c * done} ${c}`}
        transform="rotate(-90 10 10)"
        style={{ transition: 'stroke-dasharray var(--motion-fast) var(--motion-ease)' }}
      />
    </svg>
  );
}
