import { useEffect, useId, useState, type PointerEvent } from 'react';
import { SectionTabs, PROGRESS_TABS } from '../components/SectionTabs';
import { Link, useNavigate } from 'react-router';
import { toApiError } from '../api/client';
import type { Activity, ProgressSummary, SkillHistory, SkillProgress } from '../api/types';
import { ErrorNotice, PageSkeleton, StatusLine } from '../components/ui';
import { skillName } from '../i18n/skillName';
import { progressApi, sessionApi, timezone } from '../session/api';
import { dayLabel, lastDays, masteryBand, masteryStatus, masteryText, pct, STATUS_LABEL, TREND } from './mastery';
import styles from './Progress.module.css';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { Icon } from '../components/Icon';
import { streakNotes } from './streakNotes';
import { StreakFlame } from '../streak/StreakFlame';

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

const CW = 320;
const CH = 120;
const CP = { l: 34, r: 10, t: 8, b: 20 };

/** Daily mastery of one skill (single series, 0-100 %), with a table view. */
export function SkillTrend({ history }: { history: SkillHistory }) {
  const id = useId();
  const [hover, setHover] = useState<number | null>(null);
  const pts = history.points;
  if (pts.length === 0) return <p className="muted">{t('progress.trend.empty')}</p>;
  const x = (i: number) => (pts.length === 1 ? (CW + CP.l - CP.r) / 2 : CP.l + (i / (pts.length - 1)) * (CW - CP.l - CP.r));
  const y = (p: number) => CP.t + (1 - p) * (CH - CP.t - CP.b);
  const d = pts.map((p, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)} ${y(p.p_mastery).toFixed(1)}`).join(' ');
  const first = pts[0];
  const last = pts[pts.length - 1];
  const summary =
    pts.length === 1
      ? t('progress.trend.one', { p: pct(last.p_mastery), day: dayLabel(last.date) })
      : t('progress.trend.range', { from: pct(first.p_mastery), fromDay: dayLabel(first.date), to: pct(last.p_mastery), toDay: dayLabel(last.date) });
  function onMove(e: PointerEvent<SVGSVGElement>) {
    const box = e.currentTarget.getBoundingClientRect();
    const px = ((e.clientX - box.left) / box.width) * CW;
    let best = 0;
    pts.forEach((_, i) => {
      if (Math.abs(x(i) - px) < Math.abs(x(best) - px)) best = i;
    });
    setHover(best);
  }
  const h = hover !== null ? pts[hover] : null;
  return (
    <figure className={styles.trend} aria-labelledby={`${id}-c`}>
      <svg viewBox={`0 0 ${CW} ${CH}`} role="img" aria-label={t('progress.trend.aria', { summary })} className={styles.trendSvg} onPointerMove={onMove} onPointerLeave={() => setHover(null)}>
        {[0, 0.5, 1].map((t) => (
          <g key={t}>
            <line x1={CP.l} x2={CW - CP.r} y1={y(t)} y2={y(t)} className={styles.grid} />
            <text x={CP.l - 6} y={y(t) + 4} textAnchor="end" className={styles.axis}>
              {pct(t)}%
            </text>
          </g>
        ))}
        <text x={CP.l} y={CH - 4} className={styles.axis}>
          {dayLabel(first.date)}
        </text>
        {pts.length > 1 ? (
          <text x={CW - CP.r} y={CH - 4} textAnchor="end" className={styles.axis}>
            {dayLabel(last.date)}
          </text>
        ) : null}
        <path d={d} className={styles.line} />
        {pts.map((p, i) => (
          <circle key={p.date} cx={x(i)} cy={y(p.p_mastery)} r={hover === i ? 6 : 4} className={styles.point} />
        ))}
      </svg>
      <p className={styles.readout} aria-hidden="true">
        {h ? t('progress.trend.readout', { day: dayLabel(h.date), p: pct(h.p_mastery), takes: h.attempts }) : t('progress.trend.hint')}
      </p>
      <figcaption id={`${id}-c`}>{summary}</figcaption>
      <details>
        <summary className={styles.summary}>{t('progress.trend.table')}</summary>
        <table className={styles.table}>
          <thead>
            <tr>
              <th scope="col">{t('progress.col.day')}</th>
              <th scope="col">{t('progress.col.mastery')}</th>
              <th scope="col">{t('summary.takes')}</th>
            </tr>
          </thead>
          <tbody>
            {pts.map((p) => (
              <tr key={p.date}>
                <th scope="row">{dayLabel(p.date)}</th>
                <td>{pct(p.p_mastery)}%</td>
                <td>{p.attempts}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </figure>
  );
}

export function SkillRow({
  skill,
  now,
  loadHistory = progressApi.history,
}: {
  skill: SkillProgress;
  now: number;
  loadHistory?: (id: string) => Promise<SkillHistory>;
}) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const [history, setHistory] = useState<SkillHistory | null>(null);
  const [error, setError] = useState<string | null>(null);
  const status = masteryStatus(skill, now);
  const trend = skill.trend ? TREND[skill.trend] : null;
  const name = skillName(skill.skill_id);

  function toggle() {
    const next = !open;
    setOpen(next);
    if (next && !history) {
      setError(null);
      loadHistory(skill.skill_id)
        .then(setHistory)
        .catch((e) => setError(toApiError(e).code));
    }
  }

  return (
    <li className={`card ${styles.skill}`} data-status={status}>
      <div className={styles.skillHead}>
        <h3 className={styles.skillName}>
          {name}
        </h3>
        <span className={`badge ${status === 'due' ? 'v-close' : status === 'strong' ? 'v-good' : 'v-unsure'}`}>{STATUS_LABEL[status]}</span>
      </div>
      <MasteryBar skill={skill} />
      <p className={styles.skillText}>
        {masteryText(skill)}
        {trend ? (
          <>
            {' · '}
            <Icon name={trend.icon} /> {trend.label}
          </>
        ) : null}
        {skill.attempts ? <span className="muted"> · {t('progress.takes', { count: skill.attempts })}</span> : null}
      </p>
      {skill.p_mastery !== null ? (
        <button
          type="button"
          className="btn small"
          aria-expanded={open}
          aria-controls={`${id}-t`}
          aria-label={open ? t('progress.trend.hideFor', { name }) : t('progress.trend.showFor', { name })}
          onClick={toggle}
        >
          {open ? t('progress.trend.hide') : t('progress.trend.show')}
        </button>
      ) : null}
      <div id={`${id}-t`} hidden={!open}>
        {open && error ? <p className="muted">{t('progress.trend.error')}</p> : null}
        {open && !error && !history ? <StatusLine label={t('progress.trend.loading')} /> : null}
        {open && history ? <SkillTrend history={history} /> : null}
      </div>
    </li>
  );
}

/**
 * The last 28 days (7 for a new learner, whose history is all inside the last week, so the grid is
 * not mostly empty); practiced days carry a check mark as well as a fill.
 */
export function StreakCalendar({ activity, now, tz }: { activity: Activity; now: Date; tz: string }) {
  const byDay = new Map(activity.days.map((d) => [d.date, d]));
  const week = lastDays(7, now, tz);
  const isNew = activity.streak.best_days < 7 && activity.days.every((d) => week.includes(d.date));
  const span = isNew ? 7 : 28;
  const days = isNew ? week : lastDays(28, now, tz);
  const today = days[days.length - 1];
  const s = activity.streak;
  return (
    <div>
      <p className={styles.streakBig}>
        <StreakFlame days={s.current_days} size="md" showNumber={false} />{' '}
        <strong>{s.current_days}</strong> {t('progress.streak.inARow', { count: s.current_days })}
        <span className="muted"> · {t('progress.streak.best', { best: s.best_days })}</span>
      </p>
      <p className="muted" style={{ marginTop: 0 }}>
        {s.practiced_today ? t('progress.streak.today') : s.current_days > 0 ? t('progress.streak.keep') : t('progress.streak.start')}
      </p>
      {streakNotes(s).map((n) => (
        <p key={n} className="muted" style={{ marginTop: 0 }}>
          {n}
        </p>
      ))}
      <ol className={styles.calendar} aria-label={t('progress.calendar.label', { days: span })}>
        {days.map((d) => {
          const a = byDay.get(d);
          return (
            <li key={d} className={styles.day} data-practiced={a ? 'true' : 'false'} data-today={d === today || undefined}>
              {a ? <Icon name="check" /> : null}
              <span className="visually-hidden">
                {d === today ? t('progress.calendar.dayToday', { day: dayLabel(d) }) : dayLabel(d)}
                {': '}
                {a ? t('progress.calendar.practiced', { takes: a.attempts, minutes: a.minutes }) : t('progress.calendar.none')}
              </span>
            </li>
          );
        })}
      </ol>
      <p className={styles.calLegend} aria-hidden="true">
        <span className={styles.day} data-practiced="true">
          <Icon name="check" />
        </span>{' '}
        {t('progress.legend.practiced')} <span className={styles.day} data-practiced="false" /> {t('progress.calendar.none')}{' '}
        <span className={styles.day} data-practiced="false" data-today="true" /> {t('progress.legend.today')}
      </p>
    </div>
  );
}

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

export function Progress() {
  useT();
  const nav = useNavigate();
  const [summary, setSummary] = useState<ProgressSummary | null>(null);
  const [skills, setSkills] = useState<SkillProgress[] | null>(null);
  const [activity, setActivity] = useState<Activity | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const [starting, setStarting] = useState(false);
  const [now] = useState(() => Date.now());
  const [showAll, setShowAll] = useState(false);
  const tz = timezone();

  useEffect(() => {
    let cancelled = false;
    Promise.all([progressApi.summary(), progressApi.skills(), progressApi.activity(28)])
      .then(([s, k, a]) => {
        if (cancelled) return;
        setSummary(s);
        setSkills(k.skills);
        setActivity(a);
      })
      .catch((e) => !cancelled && setError(toApiError(e).code));
    return () => {
      cancelled = true;
    };
  }, [reload]);

  async function start() {
    setStarting(true);
    try {
      const s = await sessionApi.start();
      nav(`/session/${s.session_id}`);
    } catch (e) {
      setError(toApiError(e).code);
      setStarting(false);
    }
  }

  if (error)
    return (
      <ErrorNotice
        code={error}
        onRetry={() => {
          setError(null);
          setReload((n) => n + 1);
        }}
      />
    );
  if (!summary || !skills || !activity) return <PageSkeleton label={t('progress.loading')} />;

  // A focus sound with no practice yet still gets its row (and the same name), so placement's
  // three sounds are always in the list.
  const focus = summary.focus_skills.map((id) => skills.find((s) => s.skill_id === id) ?? NO_DATA(id));
  const others = skills.filter((s) => !summary.focus_skills.includes(s.skill_id));
  // A new learner has 14 skill bars; show the top 5 (focus sounds first) and keep the rest one tap away.
  const TOP = 5;
  const shownOthers = showAll ? others : others.slice(0, Math.max(0, TOP - focus.length));
  const hiddenCount = others.length - shownOthers.length;

  return (
    <section aria-labelledby="prog-h">
      <SectionTabs label="progress.tabs.label" tabs={PROGRESS_TABS} />
      <h1 id="prog-h">{t('progress.title')}</h1>
      <dl className="stat-tiles">
        <div className="card">
          <dt>{t('progress.week')}</dt>
          <dd>{t('summary.duration.m', { m: summary.minutes_last_7_days })}</dd>
        </div>
        <div className="card">
          <dt>{t('progress.average')}</dt>
          <dd>{summary.average_overall_0_100 ?? '–'}</dd>
          <dd className={styles.avgNote}>{t('progress.averageNote')}</dd>
        </div>
        {summary.due_reviews > 0 ? (
          <div className="card">
            <dt>{t('progress.due')}</dt>
            <dd>{summary.due_reviews}</dd>
          </div>
        ) : null}
      </dl>

      <h2>{t('summary.streak')}</h2>
      <StreakCalendar activity={activity} now={new Date(now)} tz={tz} />

      <h2>{t('today.focus.label')}</h2>
      {focus.length ? (
        <ul className={styles.skills} aria-label={t('today.focus.label')}>
          {focus.map((s) => (
            <SkillRow key={s.skill_id} skill={s} now={now} />
          ))}
        </ul>
      ) : (
        <p className="muted">
          {summary.placement_done ? t('progress.focus.none') : t('progress.focus.check')}{' '}
          {!summary.placement_done ? (
            <Link className={styles.textLink} to="/placement">
              {t('progress.focus.start')}
            </Link>
          ) : null}
        </p>
      )}
      {summary.placement_done ? (
        <p>
          <Link className={styles.textLink} to="/placement">
            {t('placement.retake')}
          </Link>
        </p>
      ) : null}

      {others.length ? (
        <>
          <h2>{t('progress.others.title')}</h2>
          {shownOthers.length ? (
            <ul className={styles.skills} aria-label={t('progress.others.label')}>
              {shownOthers.map((s) => (
                <SkillRow key={s.skill_id} skill={s} now={now} />
              ))}
            </ul>
          ) : null}
          {hiddenCount > 0 ? (
            <button type="button" className={`btn ${styles.showAll}`} onClick={() => setShowAll(true)}>
              {t('progress.showAll', { count: others.length + focus.length })}
            </button>
          ) : null}
        </>
      ) : null}
      <p className="muted" style={{ fontSize: 'var(--font-size-xs)' }}>
        {t('progress.bandNote')}
      </p>

      <div className="actions">
        <button type="button" className="btn primary" onClick={() => void start()} disabled={starting}>
          {starting ? t('today.starting') : summary.active_session_id ? t('today.session.new') : t('placement.result.start')}
        </button>
      </div>
    </section>
  );
}
