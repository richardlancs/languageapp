import { api, call } from '../api/client';
import type { GoalKind, WeeklyGoal } from '../api/types';
import { t } from '../i18n/i18n';
import { skillName } from '../i18n/skillName';

/** This week's goal: `null` when none is set. */
export const goalsApi = {
  current: () => call(api.GET('/v1/goals/current')) as Promise<WeeklyGoal | null>,
  set: (kind: GoalKind, target: number) => call(api.PUT('/v1/goals/current', { body: { kind, skill_id: null, target } })),
};

/** The goal in words ("Practice on 4 days this week"). */
export function goalText(g: Pick<WeeklyGoal, 'kind' | 'target' | 'skill_id'>): string {
  return t(`goal.kind.${g.kind}.text`, { target: g.target, skill: g.skill_id ? skillName(g.skill_id) : '' });
}

/** The goal offered on Today when none is set: days, not minutes, so long low-effort sessions don't count for more. */
export const SUGGESTED_GOAL = { kind: 'active_days' as const, target: 4 };
