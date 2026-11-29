import type { SkillProgress } from '../api/types';
import { getLocale, t } from '../i18n/i18n';
import type { IconName } from '../components/Icon';

export type MasteryStatus = 'no_data' | 'due' | 'measuring' | 'strong' | 'getting_there' | 'working';

export const STATUS_LABEL: Record<MasteryStatus, string> = {
  get no_data() { return t('mastery.status.no_data'); },
  get due() { return t('mastery.status.due'); },
  get measuring() { return t('mastery.status.measuring'); },
  get strong() { return t('mastery.status.strong'); },
  get getting_there() { return t('mastery.status.getting_there'); },
  get working() { return t('mastery.status.working'); },
};

/** Above this uncertainty the estimate is shown as provisional. */
export const UNCERTAIN = 0.2;

export function masteryStatus(s: SkillProgress, now: number): MasteryStatus {
  if (s.p_mastery === null) return 'no_data';
  if (s.due_at && Date.parse(s.due_at) <= now) return 'due';
  if ((s.uncertainty ?? 1) > UNCERTAIN) return 'measuring';
  if (s.p_mastery >= 0.8) return 'strong';
  if (s.p_mastery >= 0.5) return 'getting_there';
  return 'working';
}

/** The plausible range p ± uncertainty, clipped to [0, 1]. */
export function masteryBand(s: Pick<SkillProgress, 'p_mastery' | 'uncertainty'>): [number, number] | null {
  if (s.p_mastery === null) return null;
  const u = s.uncertainty ?? 0;
  return [Math.max(0, s.p_mastery - u), Math.min(1, s.p_mastery + u)];
}

export const pct = (p: number) => Math.round(p * 100);

export function masteryText(s: SkillProgress): string {
  const band = masteryBand(s);
  if (!band || s.p_mastery === null) return t('mastery.none');
  const [lo, hi] = band;
  return pct(hi) - pct(lo) >= 2
    ? t('mastery.aboutRange', { p: pct(s.p_mastery), lo: pct(lo), hi: pct(hi) })
    : t('mastery.about', { p: pct(s.p_mastery) });
}

export const TREND: Record<NonNullable<SkillProgress['trend']>, { icon: IconName; readonly label: string }> = {
  improving: { icon: 'trend-up', get label() { return t('mastery.trend.improving'); } },
  stable: { icon: 'trend-flat', get label() { return t('mastery.trend.stable'); } },
  declining: { icon: 'trend-down', get label() { return t('mastery.trend.declining'); } },
};

/** YYYY-MM-DD in the given zone (the API cuts days by `tz`). */
export function isoDay(d: Date, tz: string): string {
  return new Intl.DateTimeFormat('en-CA', { timeZone: tz, year: 'numeric', month: '2-digit', day: '2-digit' }).format(d);
}

/** The last `n` days, oldest first, ending today in `tz`. */
export function lastDays(n: number, now: Date, tz: string): string[] {
  const out: string[] = [];
  for (let i = n - 1; i >= 0; i--) out.push(isoDay(new Date(now.getTime() - i * 86_400_000), tz));
  return [...new Set(out)];
}

export function dayLabel(iso: string): string {
  const [y, m, d] = iso.split('-').map(Number);
  const loc = getLocale();
  return new Date(Date.UTC(y, m - 1, d)).toLocaleDateString(loc === 'en' ? 'en-GB' : loc, { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' });
}
