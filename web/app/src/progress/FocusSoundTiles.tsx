import { Link } from 'react-router';
import type { SkillProgress } from '../api/types';
import { Icon } from '../components/Icon';
import { skillName } from '../i18n/skillName';
import { t } from '../i18n/i18n';
import { masteryStatus, STATUS_LABEL, TREND, type MasteryStatus } from './mastery';
import { MasteryBar } from './MasteryBar';
import styles from './FocusSoundTiles.module.css';

const NO_DATA = (skill_id: string): SkillProgress => ({
  skill_id,
  display_name: '',
  p_mastery: null,
  uncertainty: null,
  trend: null,
  attempts: 0,
  last_practiced_at: null,
  stability_days: null,
  due_at: null,
});

const BADGE: Record<MasteryStatus, string> = {
  no_data: 'v-unsure',
  measuring: 'v-unsure',
  working: 'v-unsure',
  getting_there: 'v-unsure',
  due: 'v-close',
  strong: 'v-good',
};

/**
 * Today's focus sounds as tiles: the sound, its status in words, the estimate inside its likely
 * range, the trend, and a short practice on just that sound. No percentages: a single number
 * suggests more precision than per-sound verdicts have.
 */
export function FocusSoundTiles({
  focus,
  skills,
  now,
  busy,
  onPractice,
}: {
  focus: string[];
  /** null: the skills could not be loaded; the tiles still show each sound and its practice. */
  skills: SkillProgress[] | null;
  now: number;
  /** The sound whose practice is starting, or any non-null value while another start is busy. */
  busy: string | null;
  onPractice: (skillId: string) => void;
}) {
  if (focus.length === 0) return null;
  const rows = focus.slice(0, 3).map((id) => skills?.find((s) => s.skill_id === id) ?? NO_DATA(id));
  return (
    <section aria-labelledby="sounds-h" data-testid="focus-sounds">
      <div className={styles.head}>
        <h2 id="sounds-h">{t('today.focus.title')}</h2>
        <Link to="/progress">{t('home.sounds.all')}</Link>
      </div>
      {/* The engine ranks focus sounds by functional load (how much a sound matters for being understood),
          how likely the learner's first language makes the error, and current mastery (P2-11). */}
      <p className={styles.why}>{t('home.sounds.why')}</p>
      <ul className={styles.tiles}>
        {rows.map((s) => {
          const status = masteryStatus(s, now);
          const trend = s.trend && status !== 'no_data' && status !== 'measuring' ? TREND[s.trend] : null;
          const name = skillName(s.skill_id);
          return (
            <li key={s.skill_id} className={`card ${styles.tile}`} data-status={status} data-testid={`sound-${s.skill_id}`}>
              <p className={styles.name}>{name}</p>
              <p className={styles.status}>
                <span className={`badge ${BADGE[status]}`}>{STATUS_LABEL[status]}</span>
                {trend ? (
                  <span className={styles.trend}>
                    <Icon name={trend.icon} /> {trend.label}
                  </span>
                ) : null}
              </p>
              <MasteryBar skill={s} />
              <button
                type="button"
                className={`btn small ${styles.practice}`}
                disabled={busy !== null}
                aria-label={t('home.sounds.practiceFor', { sound: name })}
                onClick={() => onPractice(s.skill_id)}
              >
                {busy === s.skill_id ? t('today.starting') : t('home.sounds.practice')}
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
