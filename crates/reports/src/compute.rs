//! Pure report computation from store read-model rows.
//!
//! Window: `[week_start, week_start + 7 days)`; "days" are calendar days at
//! `week_start`'s UTC offset (the caller resolves the learner's offset).

use std::collections::{BTreeSet, HashMap, HashSet};

use clearspeak_domain::{
    CoachSource, IntelligibilityPoint, SkillDelta, SkillId, WeeklyGoal, WeeklyReport,
};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::goals::{GoalSpec, suggest_next_goal};
use crate::{iso_week, pct};

/// Skills that improved, at most this many.
pub const MAX_IMPROVED: usize = 3;
/// Skills to focus on, at most this many.
pub const MAX_FOCUS: usize = 3;
/// Smallest gain, in whole percent points, that counts as an improvement.
pub const MIN_GAIN_PCT: i32 = 1;
/// Baseline used for a skill with no earlier evidence (`p_start = None`).
pub const NEUTRAL_P: f32 = 0.5;

/// One scored attempt (read or free speech) from the analytics store.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptRow {
    /// When the attempt was scored.
    pub at: OffsetDateTime,
    /// Time the learner spent on it, milliseconds.
    pub duration_ms: u32,
    /// Skills the attempt gave evidence on.
    pub skill_ids: Vec<SkillId>,
}

/// One ended conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct ConversationRow {
    /// When it ended.
    pub ended_at: OffsetDateTime,
    /// Time spent, milliseconds.
    pub duration_ms: u32,
}

/// Mastery of one skill at the start and end of the week.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillWeek {
    /// Skill.
    pub skill_id: SkillId,
    /// `p_mastery` at the start of the week, if there was evidence.
    pub p_start: Option<f32>,
    /// `p_mastery` at the end of the week.
    pub p_end: f32,
}

/// Everything `compute_weekly_report` needs; rows outside the window are ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct WeeklyInputs {
    /// Learner.
    pub user_id: Uuid,
    /// Monday 00:00 in the learner's time zone.
    pub week_start: OffsetDateTime,
    /// Stamp for the report.
    pub generated_at: OffsetDateTime,
    /// Scored attempts.
    pub attempts: Vec<AttemptRow>,
    /// Completed sessions: `(session id, completed at)`.
    pub session_completions: Vec<(Uuid, OffsetDateTime)>,
    /// Ended conversations.
    pub conversations: Vec<ConversationRow>,
    /// Mastery snapshots (all skills with any evidence).
    pub skills: Vec<SkillWeek>,
    /// Focus candidates, best first, with `p_mastery` (from `engine::progress::focus_skills`).
    pub focus_candidates: Vec<(SkillId, f32)>,
    /// Daily intelligibility points (this week and the week before).
    pub intelligibility: Vec<IntelligibilityPoint>,
    /// Streak at the end of the week, from the store.
    pub streak_days: u32,
    /// The learner's goal for this week.
    pub goal: Option<GoalSpec>,
}

/// Week totals, shared by the report and mid-week goal progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WeekMetrics {
    /// Practice minutes (rounded down).
    pub practice_minutes: u32,
    /// Scored attempts.
    pub attempts: u32,
    /// Completed sessions (distinct IDs).
    pub sessions: u32,
    /// Ended conversations.
    pub conversations: u32,
    /// Days with a scored attempt.
    pub active_days: u8,
    /// Weekly mean intelligibility, rounded.
    pub intelligibility_mean: Option<u8>,
}

fn in_window(t: OffsetDateTime, start: OffsetDateTime) -> bool {
    t >= start && t < start + Duration::days(7)
}

fn day_string(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
}

fn week_days(start: OffsetDateTime, offset_days: i64) -> BTreeSet<String> {
    let first = start.date() + Duration::days(offset_days);
    (0..7)
        .map(|i| day_string(first + Duration::days(i)))
        .collect()
}

/// Answer-weighted mean of the points whose day is in `days`, rounded half up.
pub fn intelligibility_mean(
    points: &[IntelligibilityPoint],
    days: &BTreeSet<String>,
) -> Option<u8> {
    let (mut sum, mut n) = (0u64, 0u64);
    for p in points.iter().filter(|p| days.contains(&p.day)) {
        sum += u64::from(p.score_0_100) * u64::from(p.answers);
        n += u64::from(p.answers);
    }
    (n > 0).then(|| {
        u8::try_from((sum as f64 / n as f64).round() as u64)
            .unwrap_or(100)
            .min(100)
    })
}

/// Mean intelligibility of the week starting at `week_start`.
pub fn week_intelligibility(
    points: &[IntelligibilityPoint],
    week_start: OffsetDateTime,
) -> Option<u8> {
    intelligibility_mean(points, &week_days(week_start, 0))
}

/// Totals for the week.
pub fn metrics(i: &WeeklyInputs) -> WeekMetrics {
    let w = i.week_start;
    let off = w.offset();
    let rows: Vec<&AttemptRow> = i.attempts.iter().filter(|a| in_window(a.at, w)).collect();
    let ms: u64 = rows.iter().map(|a| u64::from(a.duration_ms)).sum::<u64>()
        + i.conversations
            .iter()
            .filter(|c| in_window(c.ended_at, w))
            .map(|c| u64::from(c.duration_ms))
            .sum::<u64>();
    let days: HashSet<Date> = rows.iter().map(|a| a.at.to_offset(off).date()).collect();
    let sessions: HashSet<Uuid> = i
        .session_completions
        .iter()
        .filter(|(_, at)| in_window(*at, w))
        .map(|(id, _)| *id)
        .collect();
    WeekMetrics {
        practice_minutes: u32::try_from(ms / 60_000).unwrap_or(u32::MAX),
        attempts: u32::try_from(rows.len()).unwrap_or(u32::MAX),
        sessions: u32::try_from(sessions.len()).unwrap_or(u32::MAX),
        conversations: u32::try_from(
            i.conversations
                .iter()
                .filter(|c| in_window(c.ended_at, w))
                .count(),
        )
        .unwrap_or(u32::MAX),
        active_days: u8::try_from(days.len()).unwrap_or(7),
        intelligibility_mean: intelligibility_mean(&i.intelligibility, &week_days(w, 0)),
    }
}

/// Compute the report; `narrative` is empty and `narrative_source` is `Template` until a writer fills them.
pub fn compute_weekly_report(i: &WeeklyInputs) -> WeeklyReport {
    let m = metrics(i);
    let w = i.week_start;

    // Attempts with evidence per skill (one count per attempt).
    let mut evidence: HashMap<&SkillId, u32> = HashMap::new();
    for a in i.attempts.iter().filter(|a| in_window(a.at, w)) {
        let uniq: HashSet<&SkillId> = a.skill_ids.iter().collect();
        for s in uniq {
            *evidence.entry(s).or_default() += 1;
        }
    }
    let mut seen = HashSet::new();
    let mut gains: Vec<(i32, SkillDelta)> = i
        .skills
        .iter()
        .filter(|s| seen.insert(s.skill_id.clone()))
        .filter_map(|s| {
            let attempts = *evidence.get(&s.skill_id)?;
            let gain = pct(s.p_end) - pct(s.p_start.unwrap_or(NEUTRAL_P));
            (gain >= MIN_GAIN_PCT).then(|| {
                (
                    gain,
                    SkillDelta {
                        skill_id: s.skill_id.clone(),
                        p_start: s.p_start,
                        p_end: s.p_end,
                        attempts,
                    },
                )
            })
        })
        .collect();
    gains.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.skill_id.cmp(&b.1.skill_id)));
    let improved: Vec<SkillDelta> = gains.into_iter().take(MAX_IMPROVED).map(|g| g.1).collect();

    let focus_next: Vec<SkillId> = i
        .focus_candidates
        .iter()
        .take(MAX_FOCUS)
        .map(|(s, _)| s.clone())
        .collect();

    let this_days = week_days(w, 0);
    let mut intelligibility: Vec<IntelligibilityPoint> = i
        .intelligibility
        .iter()
        .filter(|p| this_days.contains(&p.day))
        .cloned()
        .collect();
    intelligibility.sort_by(|a, b| a.day.cmp(&b.day));
    let prev = intelligibility_mean(&i.intelligibility, &week_days(w, -7));
    let intelligibility_change = match (m.intelligibility_mean, prev) {
        (Some(now), Some(before)) => Some(i16::from(now) - i16::from(before)),
        _ => None,
    };

    let goal: Option<WeeklyGoal> = i.goal.as_ref().map(|g| g.progress(&m, &i.skills));
    let next_goal = suggest_next_goal(&m, &i.focus_candidates);

    WeeklyReport {
        user_id: i.user_id,
        week: iso_week(w),
        week_start: w,
        practice_minutes: m.practice_minutes,
        attempts: m.attempts,
        sessions: m.sessions,
        conversations: m.conversations,
        active_days: m.active_days,
        streak_days: i.streak_days,
        improved,
        focus_next,
        intelligibility,
        intelligibility_change,
        goal,
        next_goal,
        narrative: String::new(),
        narrative_source: CoachSource::Template,
        generated_at: i.generated_at,
    }
}
