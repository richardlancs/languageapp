import type { ChoiceReason, Item, ItemChoice } from '../api/types';
import { friendlySkills } from '../courses/courseText';
import { skillLabel } from '../practice/kinds';
import { t } from '../i18n/i18n';
import { Icon, type IconName } from '../components/Icon';

const REASON: Record<ChoiceReason, { icon: IconName; readonly label: string }> = {
  focus: { icon: 'target', get label() { return t('session.reason.focus'); } },
  review: { icon: 'repeat', get label() { return t('session.reason.review'); } },
  progression: { icon: 'up', get label() { return t('session.reason.progression'); } },
  retry: { icon: 'retry', get label() { return t('session.reason.retry'); } },
  placement: { icon: 'compass', get label() { return t('session.reason.placement'); } },
  explore: { icon: 'explore', get label() { return t('session.reason.explore'); } },
};

/**
 * "Why this exercise": the engine's reason code as an icon and label, plus one sentence the client
 * composes in the UI language from the reason and the skill (the engine's English `why` is not shown).
 */
export function WhyChip({ choice }: { choice: Pick<ItemChoice, 'reason' | 'skill_id'> }) {
  const reason: ChoiceReason = choice.reason in REASON ? choice.reason : 'explore';
  const r = REASON[reason];
  const skill = skillLabel(choice.skill_id) ?? '';
  return (
    <p className="why-chip" data-reason={choice.reason}>
      <span className="why-reason">
        <Icon name={r.icon} /> {r.label}
        <span className="visually-hidden">:</span>
      </span>{' '}
      <span>{t(`session.reason.${reason}.text`, { skill })}</span>
    </p>
  );
}

/** Sounds a skill id is about: `contrast:L-R` -> L, R; `phone:L@onset` -> L; `stress:lexical` -> stress:lexical. */
export function skillSounds(skill: string): string[] {
  const [kind, rest = ''] = skill.split(':');
  if (kind === 'contrast') return rest.split('-');
  if (kind === 'phone') return [rest.split('@')[0]];
  return [skill];
}

/** Does this item train one of the lesson's skills (same skill, or a shared sound)? */
export function onLessonTarget(item: Pick<Item, 'primary_skill' | 'skills'>, lessonSkills: string[]): boolean {
  const target = new Set(lessonSkills.flatMap(skillSounds));
  const own = [item.primary_skill, ...item.skills].filter((s): s is string => !!s);
  return own.some((s) => lessonSkills.includes(s) || skillSounds(s).some((x) => target.has(x)));
}

/**
 * In a lesson the "why" line comes from the lesson itself: its target sound, or, for the practice
 * words a lesson mixes in, that it is one of your words to practice. Never an unrelated focus skill.
 */
export function LessonWhy({ item, skills }: { item: Pick<Item, 'primary_skill' | 'skills'>; skills: string[] | null }) {
  if (!skills) return null;
  const names = friendlySkills(skills);
  const target = onLessonTarget(item, skills);
  return (
    <p className="why-chip" data-reason={target ? 'lesson' : 'practice-word'}>
      <span className="why-reason">
        <Icon name={target ? 'target' : 'repeat'} /> {target ? t('lesson.why.target') : t('lesson.why.word')}
        <span className="visually-hidden">:</span>
      </span>{' '}
      <span>{target ? names : t('lesson.why.wordText')}</span>
    </p>
  );
}

/** Seconds left, given the server's elapsed time at `at` (ms epoch) and the time now. */
export function secondsLeft(budgetS: number, elapsedS: number, at: number, now: number): number {
  return Math.max(0, Math.round(budgetS - elapsedS - (now - at) / 1000));
}

export function timeLeftText(left: number): string {
  if (left <= 0) return t('session.time.up');
  if (left < 60) return t('session.time.underMinute');
  return t('session.time.minutes', { minutes: Math.ceil(left / 60) });
}

export function ProgressBar({ value, label, text }: { value: number; label: string; text: string }) {
  const pct = Math.round(Math.max(0, Math.min(1, value)) * 100);
  return (
    <div className="pbar" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-valuetext={text}>
      <i style={{ width: `${pct}%` }} />
    </div>
  );
}

/** "4 of 20 · about 6 minutes left" plus a time bar (the session ends on time or items, whichever is first). */
export function SessionProgress({ step, target, left, budget }: { step: number; target: number; left: number; budget: number }) {
  const text = t('session.progress.text', { step, target, time: timeLeftText(left) });
  return (
    <div className="session-progress">
      <p className="muted" style={{ margin: 0 }} data-testid="session-progress">
        {text}
      </p>
      <ProgressBar value={budget > 0 ? 1 - left / budget : 0} label={t('session.progress.label')} text={text} />
    </div>
  );
}
