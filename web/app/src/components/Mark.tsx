/**
 * The ClearSpeak mark: a word quantised into four bars, one per sound ("from sound to structure").
 * `levels` (0..1, four values) lets the mark carry real data, such as the live microphone level;
 * without it the bars stand at the mark's own shape. Decorative unless `label` is given.
 */
export const MARK_SHAPE = [0.42, 0.78, 1, 0.6] as const;

export function Mark({ size = 20, levels, label, className }: { size?: number; levels?: readonly number[]; label?: string; className?: string }) {
  const h = levels ?? MARK_SHAPE;
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 20 20"
      role={label ? 'img' : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      data-mark=""
    >
      {[0, 1, 2, 3].map((i) => {
        const v = Math.max(0.12, Math.min(1, h[i] ?? 0));
        const bh = 3 + v * 15;
        return <rect key={i} x={1.5 + i * 4.6} y={(20 - bh) / 2} width={3.2} height={bh} rx={1.6} style={{ fill: i === 2 ? 'var(--mark-accent, currentColor)' : 'currentColor' }} />;
      })}
    </svg>
  );
}
