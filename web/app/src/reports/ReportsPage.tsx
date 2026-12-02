import { useEffect, useId, useState, type FormEvent } from 'react';
import { api, call, toApiError } from '../api/client';
import type { GoalKind, WeeklyGoal, WeeklyReport } from '../api/types';
import { ErrorNotice, PageSkeleton } from '../components/ui';
import { formatDate, formatNumber, t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { ProgressBar } from '../session/parts';
import styles from '../speak/Speak.module.css';

/** "phone:TH" -> "the TH sound", "contrast:L-R" -> "L vs R", other ids as they are. */
export function skillLabel(id: string): string {
  const [kind, rest = ''] = id.split(':');
  if (kind === 'phone') return t('skill.phone', { phone: rest });
  if (kind === 'contrast') {
    const [a, b] = rest.split('-');
    return t('skill.contrast', { a, b });
  }
  if (id === 'stress:lexical') return t('skill.stressLexical');
  if (id === 'stress:sentence') return t('skill.stressSentence');
  return id;
}

export const GOAL_KINDS: GoalKind[] = ['practice_minutes', 'active_days', 'intelligibility'];

export function goalText(g: Pick<WeeklyGoal, 'kind' | 'target' | 'skill_id'>): string {
  return t(`goal.kind.${g.kind}.text`, { target: g.target, skill: g.skill_id ? skillLabel(g.skill_id) : '' });
}

export function GoalCard({ goal }: { goal: WeeklyGoal }) {
  const { t: tt } = useT();
  const value = goal.target > 0 ? Math.min(1, goal.progress / goal.target) : 0;
  return (
    <div className="card">
      <p style={{ marginTop: 0 }}>
        <strong>{goalText(goal)}</strong>
      </p>
      <ProgressBar value={value} label={tt('goal.progressLabel')} text={tt('goal.progressText', { progress: Math.round(goal.progress), target: goal.target })} />
      <p className="muted">{goal.met ? tt('goal.met') : tt('goal.progressText', { progress: Math.round(goal.progress), target: goal.target })}</p>
    </div>
  );
}

export function GoalForm({ initial, onSaved }: { initial: WeeklyGoal | null; onSaved: (g: WeeklyGoal) => void }) {
  const { t: tt } = useT();
  const id = useId();
  const [kind, setKind] = useState<GoalKind>(initial && GOAL_KINDS.includes(initial.kind) ? initial.kind : 'practice_minutes');
  const [target, setTarget] = useState(String(initial?.target ?? 60));
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const max = kind === 'active_days' ? 7 : kind === 'intelligibility' ? 100 : 600;

  async function submit(e: FormEvent) {
    e.preventDefault();
    const n = Number(target);
    if (!Number.isFinite(n) || n < 1 || n > max) {
      setError('validation_failed');
      return;
    }
    setSaving(true);
    setError(null);
    try {
      onSaved(await call(api.PUT('/v1/goals/current', { body: { kind, skill_id: null, target: n } })));
    } catch (err) {
      setError(toApiError(err).code);
    } finally {
      setSaving(false);
    }
  }

  return (
    <form className="card stack" onSubmit={(e) => void submit(e)} aria-labelledby={`${id}-h`}>
      <h3 id={`${id}-h`} style={{ margin: 0 }}>
        {tt('goal.setTitle')}
      </h3>
      <label htmlFor={`${id}-k`}>{tt('goal.kindLabel')}</label>
      <select id={`${id}-k`} value={kind} onChange={(e) => setKind(e.target.value as GoalKind)}>
        {GOAL_KINDS.map((k) => (
          <option key={k} value={k}>
            {tt(`goal.kind.${k}.label`)}
          </option>
        ))}
      </select>
      <label htmlFor={`${id}-t`}>{tt(`goal.kind.${kind}.unit`)}</label>
      <input id={`${id}-t`} type="number" autoComplete="off" inputMode="numeric" min={1} max={max} value={target} onChange={(e) => setTarget(e.target.value)} aria-describedby={`${id}-hint`} />
      <span id={`${id}-hint`} className="muted">
        {tt('goal.range', { max })}
      </span>
      {error ? <ErrorNotice code={error} headingLevel={3} /> : null}
      <button type="submit" className="btn primary" disabled={saving}>
        {saving ? tt('goal.saving') : tt('goal.save')}
      </button>
    </form>
  );
}

/**
 * The Monday a report week starts on, as the learner's own calendar date. `week_start` carries the
 * UTC offset of the learner's zone, so its date part is already the local Monday; formatting the
 * instant in the browser's zone would show the Sunday before when the two differ.
 */
export function weekStartLabel(weekStart: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(weekStart);
  if (!m) return formatDate(weekStart, { dateStyle: 'medium' });
  return formatDate(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])), { dateStyle: 'medium', timeZone: 'UTC' });
}

export function ReportView({ report }: { report: WeeklyReport }) {
  const { t: tt } = useT();
  const stats: [string, string][] = [
    [tt('report.minutes'), formatNumber(report.practice_minutes)],
    [tt('report.activeDays'), tt('report.daysOf7', { n: report.active_days })],
    [tt('report.streak'), formatNumber(report.streak_days)],
    [tt('report.attempts'), formatNumber(report.attempts)],
    [tt('report.conversations'), formatNumber(report.conversations)],
  ];
  return (
    <article className="stack" aria-labelledby={`rep-${report.week}`}>
      <h2 id={`rep-${report.week}`}>{tt('report.weekOf', { date: weekStartLabel(report.week_start) })}</h2>
      <p>{report.narrative}</p>
      <dl className={styles.stats}>
        {stats.map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
      {report.intelligibility_change !== null ? (
        <p>{tt('report.intelChange', { change: report.intelligibility_change })}</p>
      ) : null}
      {report.improved.length ? (
        <div className="card">
          <h3 style={{ marginTop: 0 }}>{tt('report.improved')}</h3>
          <ul>
            {report.improved.map((s) => (
              <li key={s.skill_id}>
                {tt('report.improvedRow', { skill: skillLabel(s.skill_id), from: Math.round((s.p_start ?? 0) * 100), to: Math.round(s.p_end * 100) })}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {report.focus_next.length ? (
        <div className="card">
          <h3 style={{ marginTop: 0 }}>{tt('report.focusNext')}</h3>
          <ul>
            {report.focus_next.map((s) => (
              <li key={s}>{skillLabel(s)}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {report.goal ? <GoalCard goal={report.goal} /> : null}
    </article>
  );
}

/** /reports: this week's goal plus the weekly reports. */
export function ReportsPage() {
  const { t: tt } = useT();
  const [reports, setReports] = useState<WeeklyReport[] | null>(null);
  const [goal, setGoal] = useState<WeeklyGoal | null | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);

  useEffect(() => {
    let off = false;
    call(api.GET('/v1/reports/weekly', { params: { query: { limit: 4 } } }))
      .then((p) => !off && setReports(p.reports))
      .catch((e) => !off && (setReports([]), setError(toApiError(e).code)));
    call(api.GET('/v1/goals/current'))
      .then((g) => !off && setGoal(g ?? null))
      .catch(() => !off && setGoal(null));
    return () => {
      off = true;
    };
  }, []);

  return (
    <section aria-labelledby="rep-h">
      <h1 id="rep-h">{tt('report.title')}</h1>
      <p className="lead">{tt('report.lead')}</p>
      <h2>{tt('goal.title')}</h2>
      {goal === undefined ? (
        <PageSkeleton label={tt('shell.loading')} />
      ) : (
        <>
          {goal && !editing ? <GoalCard goal={goal} /> : null}
          {!goal || editing ? (
            <GoalForm
              initial={goal}
              onSaved={(g) => {
                setGoal(g);
                setEditing(false);
              }}
            />
          ) : (
            <button type="button" className="btn" onClick={() => setEditing(true)}>
              {tt('goal.change')}
            </button>
          )}
        </>
      )}
      {error ? <ErrorNotice code={error} /> : null}
      {reports === null ? <PageSkeleton label={tt('shell.loading')} /> : reports.length === 0 ? <p className="muted">{tt('report.none')}</p> : reports.map((r) => <ReportView key={r.week} report={r} />)}
    </section>
  );
}
