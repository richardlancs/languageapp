//! Weekly reports and goals (P3-ENG-2 wiring): the Postgres [`ReportSource`] and
//! [`GoalStore`], the report and goal endpoints, and the Monday 06:00 scheduler.
//!
//! Weeks are ISO weeks in the learner's zone (`Me.time_zone`, else UTC). A week starts
//! Monday 00:00 local, carried as an `OffsetDateTime` with the zone's UTC offset at
//! that instant (a fixed offset for the whole week).

use std::str::FromStr;
use std::sync::Arc;

use clearspeak_domain::{GoalKind, SkillId, UiLocale, WeeklyGoal, WeeklyReport};
use clearspeak_events::{Event, ReportGenerated};
use clearspeak_reports::{
    AttemptRow, ConversationRow, GoalError, GoalRecord, GoalService, GoalSpec, GoalStore,
    ReportSource, SkillWeek, SourceError, WeeklyInputs, iso_week, metrics,
};
use clearspeak_store::repo;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime, Time, UtcOffset};
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::security::{b64url, b64url_decode};

/// Local hour on Mondays when the previous week's report is generated.
pub const REPORT_HOUR: u8 = 6;

/// `GoalRequest`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalRequest {
    /// Kind.
    pub kind: GoalKind,
    /// Skill (`skill_mastery` only).
    #[serde(default)]
    pub skill_id: Option<String>,
    /// Target.
    pub target: f64,
}

/// `WeeklyReportPage`.
#[derive(Debug, Clone, Serialize)]
pub struct WeeklyReportPage {
    /// Reports, newest first.
    pub reports: Vec<serde_json::Value>,
    /// Cursor of the next page.
    pub next_cursor: Option<String>,
}

fn is_week(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 8
        && b[..4].iter().all(u8::is_ascii_digit)
        && &b[4..6] == b"-W"
        && b[6..].iter().all(u8::is_ascii_digit)
        && matches!(s[6..].parse::<u8>(), Ok(1..=53))
}

fn source_err(e: impl std::fmt::Display) -> SourceError {
    SourceError::Unavailable(e.to_string())
}

fn goal_err(e: GoalError) -> CoreError {
    match e {
        GoalError::TargetOutOfRange => CoreError::field(
            "/target",
            "out_of_range",
            "Minutes 1-2000, days 1-7, mastery above 0 up to 1, or score 1-100 (whole numbers except mastery).",
        ),
        GoalError::SkillMismatch => CoreError::field(
            "/skill_id",
            "invalid_value",
            "skill_id is required for skill_mastery and must be null otherwise.",
        ),
        GoalError::Store(m) => CoreError::internal(m),
    }
}

/// Strip what the API does not serve.
fn report_json(mut v: serde_json::Value) -> serde_json::Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("user_id");
    }
    v
}

/// The Postgres read models behind `clearspeak_reports::ReportSource`.
pub struct PgReportSource {
    core: Arc<Core>,
}

impl PgReportSource {
    /// A source over this core.
    pub fn new(core: &Arc<Core>) -> Self {
        PgReportSource {
            core: Arc::clone(core),
        }
    }
}

#[async_trait::async_trait]
impl ReportSource for PgReportSource {
    async fn weekly_inputs(
        &self,
        user_id: Uuid,
        week_start: OffsetDateTime,
        now: OffsetDateTime,
    ) -> Result<WeeklyInputs, SourceError> {
        let pool = &self.core.pool;
        let end = week_start + Duration::days(7);
        let attempts = repo::reports::scored_attempts_between(pool, user_id, week_start, end)
            .await
            .map_err(source_err)?
            .into_iter()
            .map(|(at, ms, skills)| AttemptRow {
                at,
                duration_ms: u32::try_from(ms).unwrap_or(0),
                skill_ids: skills
                    .iter()
                    .filter_map(|s| SkillId::from_str(s).ok())
                    .collect(),
            })
            .collect();
        let session_completions =
            repo::reports::sessions_completed_between(pool, user_id, week_start, end)
                .await
                .map_err(source_err)?;
        let conversations =
            repo::reports::conversations_ended_between(pool, user_id, week_start, end)
                .await
                .map_err(source_err)?
                .into_iter()
                .map(|(ended_at, ms)| ConversationRow {
                    ended_at,
                    duration_ms: u32::try_from(ms.max(0)).unwrap_or(u32::MAX),
                })
                .collect();
        let skills = repo::reports::mastery_window(pool, user_id, week_start, end)
            .await
            .map_err(source_err)?
            .into_iter()
            .filter_map(|(s, p0, p1)| {
                Some(SkillWeek {
                    skill_id: SkillId::from_str(&s).ok()?,
                    p_start: p0,
                    p_end: p1,
                })
            })
            .collect();
        let state = self.core.learner_state(user_id).await.map_err(source_err)?;
        let focus_candidates = self
            .core
            .focus_skills_for(user_id, &state, 3)
            .await
            .map_err(source_err)?
            .into_iter()
            .map(|s| {
                let p = state.skills.get(&s).map_or(0.5, |m| m.p_mastery);
                (s, p)
            })
            .collect();
        let offset_s = week_start.offset().whole_seconds();
        let intelligibility = repo::reports::intelligibility_days_between(
            pool,
            user_id,
            week_start - Duration::days(7),
            end,
            offset_s,
        )
        .await
        .map_err(source_err)?
        .into_iter()
        .map(
            |(day, score, answers, last_at)| clearspeak_domain::IntelligibilityPoint {
                day,
                score_0_100: u8::try_from(score.clamp(0, 100)).unwrap_or(0),
                answers: u32::try_from(answers).unwrap_or(0),
                last_at,
            },
        )
        .collect();
        let tz = self
            .core
            .user_tz(user_id)
            .await
            .map_err(source_err)?
            .unwrap_or_else(|| "UTC".to_owned());
        let last_day = (end - Duration::seconds(1)).date();
        let (_, days, items) = repo::activity::streak_inputs(pool, user_id, &tz)
            .await
            .map_err(source_err)?;
        let days: Vec<(time::Date, u32)> = crate::progress::practice_days(days, items)
            .into_iter()
            .filter(|(d, _)| *d <= last_day)
            .collect();
        let streak_days = crate::progress::streak(&days, last_day, &tz).current_days;
        let week = iso_week(week_start);
        let goal = PgGoalStore(pool.clone())
            .current(user_id)
            .await
            .map_err(source_err)?
            .filter(|g| g.week == week)
            .map(|g| g.spec);
        Ok(WeeklyInputs {
            user_id,
            week_start,
            generated_at: now,
            attempts,
            session_completions,
            conversations,
            skills,
            focus_candidates,
            intelligibility,
            streak_days,
            goal,
        })
    }
}

/// Goals in Postgres (`goals`, one row per learner-week; `current` is the latest week).
pub struct PgGoalStore(pub clearspeak_store::PgPool);

#[async_trait::async_trait]
impl GoalStore for PgGoalStore {
    async fn current(&self, user_id: Uuid) -> Result<Option<GoalRecord>, GoalError> {
        let row = repo::reports::current_goal(&self.0, user_id)
            .await
            .map_err(|e| GoalError::Store(e.to_string()))?;
        Ok(row.and_then(|r| {
            let kind: GoalKind = serde_json::from_value(serde_json::Value::String(r.kind)).ok()?;
            let skill_id = match r.skill_id {
                Some(s) => Some(SkillId::from_str(&s).ok()?),
                None => None,
            };
            Some(GoalRecord {
                week: r.week,
                spec: GoalSpec {
                    kind,
                    skill_id,
                    target: r.target,
                },
                achieved_at: r.achieved_at,
            })
        }))
    }

    async fn put(&self, user_id: Uuid, record: GoalRecord) -> Result<(), GoalError> {
        let kind = serde_json::to_value(record.spec.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        repo::reports::put_goal(
            &self.0,
            user_id,
            &repo::reports::GoalRow {
                week: record.week,
                kind,
                skill_id: record.spec.skill_id.map(|s| s.to_string()),
                target: record.spec.target,
                achieved_at: record.achieved_at,
            },
        )
        .await
        .map_err(|e| GoalError::Store(e.to_string()))
    }
}

impl Core {
    /// Monday 00:00 of the week containing `at` in the learner's zone, at that zone's
    /// current UTC offset.
    pub async fn week_start_for(
        &self,
        user_id: Uuid,
        at: OffsetDateTime,
    ) -> CoreResult<OffsetDateTime> {
        let tz = self
            .user_tz(user_id)
            .await?
            .unwrap_or_else(|| "UTC".to_owned());
        let off = repo::reports::utc_offset_s(&self.pool, &tz, at).await?;
        let off = UtcOffset::from_whole_seconds(off).unwrap_or(UtcOffset::UTC);
        let local = at.to_offset(off);
        let monday =
            local.date() - Duration::days(i64::from(local.weekday().number_days_from_monday()));
        Ok(monday.with_time(Time::MIDNIGHT).assume_offset(off))
    }

    /// `GET /v1/reports/weekly`.
    pub async fn list_reports(
        &self,
        user_id: Uuid,
        limit: Option<&str>,
        cursor: Option<&str>,
    ) -> CoreResult<WeeklyReportPage> {
        let bad = |p: &str| CoreError::with_detail(ErrorCode::BadRequest, format!("Invalid {p}."));
        let limit: i64 = match limit {
            None => 20,
            Some(s) => s
                .parse()
                .ok()
                .filter(|n| (1..=100).contains(n))
                .ok_or_else(|| bad("limit"))?,
        };
        let before = match cursor {
            None => None,
            Some(c) => {
                let w = (!c.is_empty() && c.len() <= 512)
                    .then(|| b64url_decode(c))
                    .flatten()
                    .and_then(|r| String::from_utf8(r).ok())
                    .filter(|w| is_week(w))
                    .ok_or_else(|| bad("cursor"))?;
                Some(w)
            }
        };
        let mut rows =
            repo::reports::list_reports(&self.pool, user_id, before.as_deref(), limit + 1).await?;
        let next_cursor = if rows.len() as i64 > limit {
            rows.truncate(limit as usize);
            rows.last().map(|(w, _)| b64url(w.as_bytes()))
        } else {
            None
        };
        Ok(WeeklyReportPage {
            reports: rows.into_iter().map(|(_, r)| report_json(r)).collect(),
            next_cursor,
        })
    }

    /// `GET /v1/reports/weekly/{week}`.
    pub async fn get_report(&self, user_id: Uuid, week: &str) -> CoreResult<serde_json::Value> {
        if !is_week(week) {
            return Err(CoreError::with_detail(
                ErrorCode::BadRequest,
                "week must look like 2026-W48.",
            ));
        }
        repo::reports::get_report(&self.pool, user_id, week)
            .await?
            .map(report_json)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound))
    }

    async fn goal_progress(
        self: &Arc<Self>,
        user_id: Uuid,
        now: OffsetDateTime,
    ) -> CoreResult<Option<WeeklyGoal>> {
        let start = self.week_start_for(user_id, now).await?;
        let inputs = PgReportSource::new(self)
            .weekly_inputs(user_id, start, now)
            .await
            .map_err(CoreError::internal)?;
        let m = metrics(&inputs);
        GoalService::new(PgGoalStore(self.pool.clone()))
            .progress(user_id, &iso_week(start), &m, &inputs.skills, now)
            .await
            .map_err(goal_err)
    }

    /// `GET /v1/goals/current`.
    pub async fn current_goal(self: &Arc<Self>, user_id: Uuid) -> CoreResult<Option<WeeklyGoal>> {
        self.goal_progress(user_id, OffsetDateTime::now_utc()).await
    }

    /// `PUT /v1/goals/current`.
    pub async fn set_goal(
        self: &Arc<Self>,
        user_id: Uuid,
        req: GoalRequest,
    ) -> CoreResult<WeeklyGoal> {
        let skill_id =
            match req.skill_id.as_deref() {
                None => None,
                Some(s) => Some(SkillId::from_str(s).map_err(|_| {
                    CoreError::field("/skill_id", "invalid_format", "Not a skill ID.")
                })?),
            };
        if !req.target.is_finite() || !(0.0..=10_080.0).contains(&req.target) {
            return Err(goal_err(GoalError::TargetOutOfRange));
        }
        let now = OffsetDateTime::now_utc();
        let start = self.week_start_for(user_id, now).await?;
        GoalService::new(PgGoalStore(self.pool.clone()))
            .set(
                user_id,
                &iso_week(start),
                GoalSpec {
                    kind: req.kind,
                    skill_id,
                    target: req.target as f32,
                },
            )
            .await
            .map_err(goal_err)?;
        self.goal_progress(user_id, now)
            .await?
            .ok_or_else(|| CoreError::internal("goal not found after set"))
    }

    /// Generate (and email, if opted in) the previous week's report for every learner
    /// whose local time is Monday 06:00 or later and who has none yet. Returns how many
    /// were generated. Idempotent: run it every few minutes.
    pub async fn run_weekly_reports(self: &Arc<Self>, now: OffsetDateTime) -> CoreResult<u32> {
        let mut made = 0;
        for (user_id, _tz, locale, email_opt_in, email) in
            repo::reports::report_candidates(&self.pool, now).await?
        {
            let this_week = self.week_start_for(user_id, now).await?;
            let local = now.to_offset(this_week.offset());
            if local - this_week < Duration::hours(i64::from(REPORT_HOUR)) {
                continue;
            }
            let start = this_week - Duration::days(7);
            let week = iso_week(start);
            if repo::reports::report_exists(&self.pool, user_id, &week).await? {
                continue;
            }
            let locale = UiLocale::ALL
                .into_iter()
                .find(|l| l.as_str() == locale)
                .unwrap_or(UiLocale::En);
            let report = self.generate_report(user_id, start, locale, now).await?;
            made += 1;
            let mut emailed = false;
            if let Some(sender) = &self.p3.email {
                match clearspeak_reports::deliver_weekly_email(
                    sender.as_ref(),
                    email_opt_in,
                    &email,
                    &report,
                    locale,
                )
                .await
                {
                    Ok(clearspeak_reports::Delivery::Sent) => {
                        repo::reports::mark_emailed(&self.pool, user_id, &week).await?;
                        emailed = true;
                    }
                    Ok(clearspeak_reports::Delivery::SkippedNoConsent) => {}
                    Err(e) => tracing::warn!(%user_id, error = %e, "weekly report email failed"),
                }
            }
            self.publish(Event::ReportGenerated(ReportGenerated {
                user_id,
                week,
                emailed,
                ts: now,
            }))
            .await;
        }
        Ok(made)
    }

    /// Compute, write and store one report.
    pub async fn generate_report(
        self: &Arc<Self>,
        user_id: Uuid,
        week_start: OffsetDateTime,
        locale: UiLocale,
        now: OffsetDateTime,
    ) -> CoreResult<WeeklyReport> {
        let report = clearspeak_reports::generate_weekly_report(
            &PgReportSource::new(self),
            self.p3.report_writer.as_ref(),
            user_id,
            week_start,
            locale,
            now,
        )
        .await
        .map_err(CoreError::internal)?;
        let json = serde_json::to_value(&report).map_err(CoreError::internal)?;
        repo::reports::upsert_report(&self.pool, user_id, &report.week, &json).await?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn week_labels() {
        assert!(is_week("2026-W48"));
        assert!(!is_week("2026-W54"));
        assert!(!is_week("2026-48"));
    }
}
