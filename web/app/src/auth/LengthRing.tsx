/**
 * Password length as a check-circle (P5-UX-7, closure), instead of a "weak / strong" label: a
 * hollow circle with a faint check while the password is short, filled with a white check once
 * the rule is met. (A ring that closed as you typed read as a loading spinner.) Decorative: the
 * hint text next to it states the rule.
 */
export function LengthRing({ length, min }: { length: number; min: number }) {
  const done = length >= min;
  return (
    <svg className="length-ring" data-complete={done || undefined} viewBox="0 0 20 20" width="20" height="20" aria-hidden="true" focusable="false">
      <circle
        cx="10"
        cy="10"
        r="8"
        fill={done ? 'var(--color-verdict-good)' : 'none'}
        stroke={done ? 'var(--color-verdict-good)' : 'var(--color-text-muted)'}
        strokeWidth="1.5"
        style={{ transition: 'fill var(--motion-fast) var(--motion-ease), stroke var(--motion-fast) var(--motion-ease)' }}
      />
      <path
        d="M6.5 10.2l2.4 2.4 4.6-4.8"
        fill="none"
        stroke={done ? 'var(--color-surface)' : 'var(--color-text-muted)'}
        strokeOpacity={done ? 1 : 0.45}
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
        style={{ transition: 'stroke var(--motion-fast) var(--motion-ease)' }}
      />
    </svg>
  );
}
