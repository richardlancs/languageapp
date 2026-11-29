import type { Streak } from '../api/types';
import { t } from '../i18n/i18n';

/**
 * Short forgiveness lines under the streak (P5-UX-8): a freeze that covered yesterday, a
 * repair still open today, or a reminder that one sentence is enough. Older servers omit
 * the fields, so nothing is shown.
 */
export function streakNotes(s: Streak): string[] {
  if (s.current_days === 0) return [];
  const out: string[] = [];
  if (s.freeze_covered_yesterday) out.push(t('progress.streak.freezeCovered'));
  if (s.repair_needed_today) out.push(t('progress.streak.repair'));
  else if (s.at_risk) out.push(t('progress.streak.atRisk'));
  return out;
}
