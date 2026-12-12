import type { SkillProgress } from '../api/types';
import { masteryBand, pct } from './mastery';
import styles from './Progress.module.css';

/** Mastery bar: the estimate (solid) inside its likely range (light band); the text says the same. */
export function MasteryBar({ skill }: { skill: SkillProgress }) {
  const band = masteryBand(skill);
  return (
    <div className={styles.bar} aria-hidden="true">
      {band ? (
        <>
          <span className={styles.band} style={{ left: `${pct(band[0])}%`, width: `${pct(band[1]) - pct(band[0])}%` }} />
          <span className={styles.fill} style={{ width: `${pct(skill.p_mastery ?? 0)}%` }} />
          <span className={styles.mark} style={{ left: `${pct(skill.p_mastery ?? 0)}%` }} />
        </>
      ) : (
        <span className={styles.empty} />
      )}
    </div>
  );
}
