//! The read-model port, report generation, and an in-memory source.

use std::collections::{BTreeMap, HashSet};

use clearspeak_domain::{IntelligibilityPoint, SkillId, UiLocale, WeeklyReport};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::compute::{AttemptRow, ConversationRow, SkillWeek, WeeklyInputs, compute_weekly_report};
use crate::goals::GoalSpec;
use crate::{ReportWriter, check_numbers};

/// Read-model failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// The store could not answer.
    #[error("report source: {0}")]
    Unavailable(String),
}

/// Store read models for one learner-week. `phase3/streaming` implements it over Postgres.
#[async_trait::async_trait]
pub trait ReportSource: Send + Sync + 'static {
    /// Rows for the week starting at `week_start` (Monday 00:00, learner offset).
    async fn weekly_inputs(
        &self,
        user_id: Uuid,
        week_start: OffsetDateTime,
        now: OffsetDateTime,
    ) -> Result<WeeklyInputs, SourceError>;
}

/// Compute the report for a week and let `writer` write the narrative.
pub async fn generate_weekly_report(
    source: &dyn ReportSource,
    writer: &dyn ReportWriter,
    user_id: Uuid,
    week_start: OffsetDateTime,
    locale: UiLocale,
    now: OffsetDateTime,
) -> Result<WeeklyReport, SourceError> {
    let inputs = source.weekly_inputs(user_id, week_start, now).await?;
    let mut report = compute_weekly_report(&inputs);
    let (text, src) = writer.write(&report, locale).await;
    // Last line of defence, whatever the writer is.
    if check_numbers(&report, &text).is_ok() {
        report.narrative = text;
        report.narrative_source = src;
    } else {
        report.narrative = crate::templates::template_narrative(&report, locale);
        report.narrative_source = clearspeak_domain::CoachSource::Template;
    }
    Ok(report)
}

/// In-app JSON of a report (`GET /v1/reports/weekly`).
pub fn in_app_json(report: &WeeklyReport) -> serde_json::Value {
    serde_json::to_value(report).unwrap_or(serde_json::Value::Null)
}

/// One mastery observation.
#[derive(Debug, Clone, PartialEq)]
pub struct MasteryPoint {
    /// Skill.
    pub skill_id: SkillId,
    /// When the estimate was written.
    pub at: OffsetDateTime,
    /// `p_mastery` after the update.
    pub p: f32,
}

/// Raw history of one learner, as the analytics store keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryHistory {
    /// Learner.
    pub user_id: Uuid,
    /// Scored attempts.
    pub attempts: Vec<AttemptRow>,
    /// Completed sessions.
    pub sessions: Vec<(Uuid, OffsetDateTime)>,
    /// Ended conversations.
    pub conversations: Vec<ConversationRow>,
    /// Mastery log.
    pub mastery: Vec<MasteryPoint>,
    /// Daily intelligibility points.
    pub intelligibility: Vec<IntelligibilityPoint>,
    /// Goal for the week.
    pub goal: Option<GoalSpec>,
}

/// In-memory [`ReportSource`] over one learner's raw history (tests, dev).
#[derive(Debug, Clone)]
pub struct MemorySource(pub MemoryHistory);

fn latest_p(h: &MemoryHistory, id: &SkillId, before: OffsetDateTime) -> Option<f32> {
    h.mastery
        .iter()
        .filter(|m| &m.skill_id == id && m.at < before)
        .max_by_key(|m| m.at)
        .map(|m| m.p)
}

/// Streak ending on the last day of the week, with one day of grace.
fn streak(h: &MemoryHistory, week_end: OffsetDateTime) -> u32 {
    let off = week_end.offset();
    let days: HashSet<Date> = h
        .attempts
        .iter()
        .filter(|a| a.at < week_end)
        .map(|a| a.at.to_offset(off).date())
        .collect();
    let last = (week_end - Duration::days(1)).date();
    let mut d = if days.contains(&last) {
        last
    } else if days.contains(&(last - Duration::days(1))) {
        last - Duration::days(1)
    } else {
        return 0;
    };
    let mut n = 0;
    while days.contains(&d) {
        n += 1;
        d -= Duration::days(1);
    }
    n
}

#[async_trait::async_trait]
impl ReportSource for MemorySource {
    async fn weekly_inputs(
        &self,
        user_id: Uuid,
        week_start: OffsetDateTime,
        now: OffsetDateTime,
    ) -> Result<WeeklyInputs, SourceError> {
        let h = &self.0;
        if h.user_id != user_id {
            return Err(SourceError::Unavailable("unknown user".into()));
        }
        let week_end = week_start + Duration::days(7);
        let ids: BTreeMap<&SkillId, ()> = h.mastery.iter().map(|m| (&m.skill_id, ())).collect();
        let skills: Vec<SkillWeek> = ids
            .keys()
            .filter_map(|id| {
                Some(SkillWeek {
                    skill_id: (*id).clone(),
                    p_start: latest_p(h, id, week_start),
                    p_end: latest_p(h, id, week_end)?,
                })
            })
            .collect();
        let mut focus: Vec<(SkillId, f32)> = skills
            .iter()
            .filter(|s| s.p_end < clearspeak_engine::progress::MASTERED)
            .map(|s| (s.skill_id.clone(), s.p_end))
            .collect();
        focus.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        Ok(WeeklyInputs {
            user_id,
            week_start,
            generated_at: now,
            attempts: h.attempts.clone(),
            session_completions: h.sessions.clone(),
            conversations: h.conversations.clone(),
            skills,
            focus_candidates: focus,
            intelligibility: h.intelligibility.clone(),
            streak_days: streak(h, week_end),
            goal: h.goal.clone(),
        })
    }
}
