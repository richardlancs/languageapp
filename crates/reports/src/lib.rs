//! Weekly report and goals (P3-ENG-2).
//!
//! `compute_weekly_report` (added by `phase3/reports`) turns stored data into a
//! [`WeeklyReport`] with every number filled in; a [`ReportWriter`] then
//! writes `narrative`. LLM writers reuse `clearspeak_llm::CoachProvider` and
//! must pass [`check_numbers`]: every number in the text must be one of the
//! report's numbers. Template text is the fallback. Email goes only to
//! learners who opted in (`Me.notifications.weekly_report_email`), through
//! local SMTP (Mailpit) in this phase.

#![forbid(unsafe_code)]

mod compute;
mod email;
mod goals;
mod source;
mod templates;
mod writer;

pub use compute::*;
pub use email::*;
pub use goals::*;
pub use source::*;
pub use templates::{
    fill, goal_text, goal_value, keys as locale_keys, skill_label, template_narrative,
    text as locale_text,
};
pub use writer::*;

use clearspeak_domain::{CoachSource, GoalKind, UiLocale, WeeklyReport};
use time::OffsetDateTime;

/// A 0..1 probability as a whole percent (round half away from zero).
pub fn pct(p: f32) -> i32 {
    (f64::from(p) * 100.0).round() as i32
}

/// ISO week label (`2026-W48`) of a time, in that time's offset.
pub fn iso_week(at: OffsetDateTime) -> String {
    let (year, week, _) = at.to_iso_week_date();
    format!("{year}-W{week:02}")
}

/// Every number the narrative may mention.
pub fn report_numbers(r: &WeeklyReport) -> Vec<f64> {
    let mut v: Vec<f64> = vec![
        f64::from(r.practice_minutes),
        f64::from(r.attempts),
        f64::from(r.sessions),
        f64::from(r.conversations),
        f64::from(r.active_days),
        f64::from(r.streak_days),
    ];
    if let Some(c) = r.intelligibility_change {
        v.push(f64::from(c));
        v.push(f64::from(c.unsigned_abs()));
    }
    for p in &r.intelligibility {
        v.push(f64::from(p.score_0_100));
    }
    for d in &r.improved {
        v.push((f64::from(d.p_end) * 100.0).round());
        if let Some(s) = d.p_start {
            v.push((f64::from(s) * 100.0).round());
            v.push((f64::from(d.p_end - s) * 100.0).round());
        }
    }
    if !r.intelligibility.is_empty() {
        let (mut sum, mut n) = (0u64, 0u64);
        for p in &r.intelligibility {
            sum += u64::from(p.score_0_100) * u64::from(p.answers);
            n += u64::from(p.answers);
        }
        if n > 0 {
            v.push((sum as f64 / n as f64).round());
        }
    }
    for g in r.goal.iter().chain(r.next_goal.iter()) {
        v.push(f64::from(g.target));
        v.push(f64::from(g.progress));
        if g.kind == GoalKind::SkillMastery {
            v.push(f64::from(pct(g.target)));
            v.push(f64::from(pct(g.progress)));
        }
    }
    v
}

/// Grounding check: every number written in `text` (ASCII digits) must be one
/// of [`report_numbers`]. Returns the first ungrounded number.
pub fn check_numbers(r: &WeeklyReport, text: &str) -> Result<(), String> {
    let allowed = report_numbers(r);
    let mut cur = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || (c == '.' && !cur.is_empty()) {
            cur.push(c);
        } else if !cur.is_empty() {
            let token = cur.trim_end_matches('.');
            let n: f64 = token.parse().map_err(|_| token.to_string())?;
            if !allowed.iter().any(|a| (a - n).abs() < 1e-6) {
                return Err(token.to_string());
            }
            cur.clear();
        }
    }
    Ok(())
}

/// Writes the narrative of a computed report. Never fails: falls back to a template.
#[async_trait::async_trait]
pub trait ReportWriter: Send + Sync + 'static {
    /// Narrative and where it came from.
    async fn write(&self, report: &WeeklyReport, locale: UiLocale) -> (String, CoachSource);
}

#[cfg(test)]
mod tests {
    use super::*;
    use clearspeak_domain::{SkillDelta, WeeklyGoal};
    use time::macros::datetime;
    use uuid::Uuid;

    fn report() -> WeeklyReport {
        WeeklyReport {
            user_id: Uuid::nil(),
            week: "2026-W48".into(),
            week_start: OffsetDateTime::UNIX_EPOCH,
            practice_minutes: 42,
            attempts: 61,
            sessions: 5,
            conversations: 1,
            active_days: 4,
            streak_days: 9,
            improved: vec![SkillDelta {
                skill_id: "phone:TH".parse().unwrap(),
                p_start: Some(0.4),
                p_end: 0.55,
                attempts: 12,
            }],
            focus_next: vec![],
            intelligibility: vec![],
            intelligibility_change: Some(-3),
            goal: Some(WeeklyGoal {
                kind: clearspeak_domain::GoalKind::PracticeMinutes,
                skill_id: None,
                target: 60.0,
                progress: 42.0,
                met: false,
            }),
            next_goal: None,
            narrative: String::new(),
            narrative_source: CoachSource::Template,
            generated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn numbers_must_be_grounded() {
        let r = report();
        assert!(check_numbers(&r, "You practiced 42 minutes on 4 days. TH rose to 55%.").is_ok());
        assert!(check_numbers(&r, "Your intelligibility fell 3 points.").is_ok());
        assert_eq!(
            check_numbers(&r, "You practiced 45 minutes.").unwrap_err(),
            "45"
        );
    }

    #[test]
    fn iso_week_label() {
        assert_eq!(iso_week(datetime!(2026-11-27 10:00 UTC)), "2026-W48");
        assert_eq!(iso_week(datetime!(2027-01-01 10:00 UTC)), "2026-W53");
    }
}
