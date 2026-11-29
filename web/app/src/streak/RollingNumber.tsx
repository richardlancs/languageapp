import styles from './StreakFlame.module.css';

/**
 * Odometer number: digits that change slide out (old) and in (new) in the same slot, upward when
 * the value grows and downward when it shrinks; digits that stay the same hold still. Tabular
 * figures keep the width steady. Purely visual (aria-hidden): callers say the value in words.
 */
export function RollingNumber({ from, to, play, delayMs = 0 }: { from: number; to: number; play: boolean; delayMs?: number }) {
  if (!play || from === to) {
    return (
      <span className={styles.rolling} aria-hidden="true">
        {to}
      </span>
    );
  }
  const a = String(from);
  const b = String(to);
  const len = Math.max(a.length, b.length);
  const old = a.padStart(len, ' ');
  const neu = b.padStart(len, ' ');
  const dir = to > from ? 'up' : 'down';
  return (
    <span className={styles.rolling} aria-hidden="true" data-dir={dir} style={{ ['--roll-delay' as string]: `${delayMs}ms` }}>
      {[...neu].map((d, i) =>
        d === old[i] ? (
          <span key={i} className={styles.slot}>
            {d}
          </span>
        ) : (
          <span key={i} className={styles.slot} data-rolling="">
            <span className={styles.digitOut}>{old[i] === ' ' ? ' ' : old[i]}</span>
            <span className={styles.digitIn}>{d === ' ' ? '' : d}</span>
          </span>
        ),
      )}
    </span>
  );
}
