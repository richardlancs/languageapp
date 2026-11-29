//! Progress (P2-BE-1): headline numbers, mastery per skill, per-skill history and
//! the activity calendar with streaks. Mastery comes from `mastery_states`
//! (written by the event pipeline and the placement); days are cut in the
//! learner's time zone (`tz`, IANA, Postgres's zone database).

use std::collections::BTreeMap;
use std::str::FromStr;

use clearspeak_domain::{SkillId, Trend};
use clearspeak_store::repo;
use serde::Serialize;
use time::{Date, OffsetDateTime, Time};
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};

/// `Streak`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Streak {
    /// Consecutive days ending today or yesterday.
    pub current_days: u32,
    /// Longest run.
    pub best_days: u32,
    /// Practised today.
    pub practised_today: bool,
    /// Zone used.
    pub timezone: String,
}

/// `ProgressSummary`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProgressSummary {
    /// All attempts.
    pub attempts_total: i64,
    /// Attempts in the last 7 local days.
    pub attempts_last_7_days: i64,
    /// Mean overall score over the last 7 local days.
    pub average_overall_0_100: Option<u8>,
    /// Same as `streak.current_days`.
    pub streak_days: u32,
    /// Focus skills (at most 3).
    pub focus_skills: Vec<SkillId>,
    /// Always false from 1.1.
    pub is_stub: bool,
    /// Streak.
    pub streak: Streak,
    /// Practice minutes over the last 7 local days.
    pub minutes_last_7_days: i64,
    /// Skills due now.
    pub due_reviews: u32,
    /// Placement finished.
    pub placement_done: bool,
    /// Active session to resume.
    pub active_session_id: Option<Uuid>,
}

/// `SkillProgress`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkillProgress {
    /// Skill.
    pub skill_id: SkillId,
    /// Name.
    pub display_name: String,
    /// Mastery (`None` for a focus skill without evidence).
    pub p_mastery: Option<f32>,
    /// Uncertainty.
    pub uncertainty: Option<f32>,
    /// Trend.
    pub trend: Option<Trend>,
    /// Attempts.
    pub attempts: u32,
    /// Last practice.
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_practiced_at: Option<OffsetDateTime>,
    /// FSRS stability (`None` before the first review).
    pub stability_days: Option<f32>,
    /// Next review.
    #[serde(with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
}

/// `SkillProgressList`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkillProgressList {
    /// Skills.
    pub skills: Vec<SkillProgress>,
    /// Always false from 1.1.
    pub is_stub: bool,
}

/// `SkillHistoryPoint`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkillHistoryPoint {
    /// Local date.
    pub date: String,
    /// Last mastery of the day.
    pub p_mastery: f32,
    /// Evidence that day.
    pub attempts: i64,
}

/// `SkillHistory`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkillHistory {
    /// Skill.
    pub skill_id: SkillId,
    /// Points, oldest first.
    pub points: Vec<SkillHistoryPoint>,
}

/// `ActivityDay`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActivityDay {
    /// Local date.
    pub date: String,
    /// Scored attempts.
    pub attempts: i64,
    /// Practice minutes.
    pub minutes: i64,
}

/// `Activity`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Activity {
    /// Days with practice, oldest first.
    pub days: Vec<ActivityDay>,
    /// Streak.
    pub streak: Streak,
}

fn bad(param: &str) -> CoreError {
    CoreError::with_detail(
        ErrorCode::BadRequest,
        format!("Invalid query parameter `{param}`."),
    )
}

pub(crate) fn tz_shape_ok(tz: &str) -> bool {
    // OpenAPI: ^[A-Za-z_]+(/[A-Za-z0-9_+-]+)*$, at most 64 characters.
    if tz.is_empty() || tz.len() > 64 {
        return false;
    }
    let mut parts = tz.split('/');
    let first = parts.next().unwrap_or("");
    !first.is_empty()
        && first.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')
        && parts.all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
        })
}

/// `days` query parameter: integer in `1..=365`, default `default`.
pub fn parse_days(raw: Option<&str>, default: i32) -> CoreResult<i32> {
    match raw {
        None => Ok(default),
        Some(s) => s
            .parse::<i32>()
            .ok()
            .filter(|n| (1..=365).contains(n))
            .ok_or_else(|| bad("days")),
    }
}

/// Current and best streak from sorted distinct practice days.
pub fn streak(days: &[Date], today: Date, tz: &str) -> Streak {
    let mut best = 0u32;
    let mut run = 0u32;
    let mut prev: Option<Date> = None;
    for &d in days {
        run = match prev {
            Some(p) if p.next_day() == Some(d) => run + 1,
            _ => 1,
        };
        best = best.max(run);
        prev = Some(d);
    }
    let practised_today = days.last() == Some(&today);
    let yesterday = today.previous_day();
    let current = match days.last() {
        Some(&last) if last == today || Some(last) == yesterday => run,
        _ => 0,
    };
    Streak {
        current_days: current,
        best_days: best,
        practised_today,
        timezone: tz.to_owned(),
    }
}

fn date_str(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
}

impl Core {
    /// Validate the `tz` query parameter (default `UTC`); unknown zones are `400`.
    pub async fn time_zone(&self, tz: Option<&str>) -> CoreResult<String> {
        let tz = tz.unwrap_or("UTC");
        if !tz_shape_ok(tz) || !repo::activity::tz_known(&self.pool, tz).await? {
            return Err(bad("tz"));
        }
        Ok(tz.to_owned())
    }

    async fn streak_for(&self, user_id: Uuid, tz: &str) -> CoreResult<Streak> {
        let (today, days) = repo::activity::streak_inputs(&self.pool, user_id, tz).await?;
        Ok(streak(&days, today, tz))
    }

    /// `GET /v1/progress/summary`.
    pub async fn progress_summary(
        &self,
        user_id: Uuid,
        tz: Option<&str>,
    ) -> CoreResult<ProgressSummary> {
        let tz = self.time_zone(tz).await?;
        // Independent reads run concurrently: latency is the slowest, not the sum.
        let (numbers, streak, days7, state, active_session_id) = tokio::try_join!(
            async {
                repo::activity::week_numbers(&self.pool, user_id, &tz)
                    .await
                    .map_err(CoreError::from)
            },
            self.streak_for(user_id, &tz),
            async {
                repo::activity::days(&self.pool, user_id, &tz, 7)
                    .await
                    .map_err(CoreError::from)
            },
            self.learner_state(user_id),
            async {
                repo::sessions::active_id(&self.pool, user_id)
                    .await
                    .map_err(CoreError::from)
            },
        )?;
        let (total, week, avg) = numbers;
        let seconds: i64 = days7.iter().map(|d| d.2).sum();
        let now = OffsetDateTime::now_utc();
        let mut focus = self.engine.focus_skills(&state, 3);
        focus.truncate(3);
        let due = self.engine.due_skills(&state, now).len();
        Ok(ProgressSummary {
            attempts_total: total,
            attempts_last_7_days: week,
            average_overall_0_100: avg.map(|a| a.round().clamp(0.0, 100.0) as u8),
            streak_days: streak.current_days,
            focus_skills: focus,
            is_stub: false,
            streak,
            minutes_last_7_days: (seconds + 30) / 60,
            due_reviews: u32::try_from(due).unwrap_or(u32::MAX),
            placement_done: state.placement_done,
            active_session_id,
        })
    }

    /// `GET /v1/progress/skills`: skills with evidence, then focus skills without.
    pub async fn progress_skills(&self, user_id: Uuid) -> CoreResult<SkillProgressList> {
        let now = OffsetDateTime::now_utc();
        let since = (now - time::Duration::days(14)).date();
        let (state, daily_rows) = tokio::try_join!(self.learner_state(user_id), async {
            repo::learner::daily_since(&self.pool, user_id, since)
                .await
                .map_err(CoreError::from)
        })?;
        let mut daily: BTreeMap<String, Vec<(OffsetDateTime, f32)>> = BTreeMap::new();
        for (skill, day, p) in daily_rows {
            daily
                .entry(skill)
                .or_default()
                .push((day.with_time(Time::MIDNIGHT).assume_utc(), p));
        }
        let mut skills: Vec<SkillProgress> = state
            .skills
            .values()
            .map(|m| {
                let hist = daily
                    .get(&m.skill_id.to_string())
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                SkillProgress {
                    skill_id: m.skill_id.clone(),
                    display_name: self.engine.display_name(&m.skill_id),
                    p_mastery: Some(m.p_mastery.clamp(0.0, 1.0)),
                    uncertainty: Some(m.uncertainty.clamp(0.0, 1.0)),
                    trend: self.engine.trend(hist, now).or(m.trend),
                    attempts: m.attempts,
                    last_practiced_at: m.last_practiced_at,
                    stability_days: (m.stability > 0.0).then_some(m.stability),
                    due_at: m.due_at,
                }
            })
            .collect();
        for f in self.engine.focus_skills(&state, 3) {
            if !state.skills.contains_key(&f) {
                skills.push(SkillProgress {
                    display_name: self.engine.display_name(&f),
                    skill_id: f,
                    p_mastery: None,
                    uncertainty: None,
                    trend: None,
                    attempts: 0,
                    last_practiced_at: None,
                    stability_days: None,
                    due_at: None,
                });
            }
        }
        Ok(SkillProgressList {
            skills,
            is_stub: false,
        })
    }

    /// `GET /v1/progress/skills/{skill_id}/history`. `404` for a skill that is
    /// neither in the skill table nor has evidence.
    pub async fn skill_history(
        &self,
        user_id: Uuid,
        skill: &str,
        days: Option<&str>,
        tz: Option<&str>,
    ) -> CoreResult<SkillHistory> {
        let skill_id = SkillId::from_str(skill).map_err(|_| {
            CoreError::with_detail(ErrorCode::BadRequest, "Path parameter must be a skill ID.")
        })?;
        let days = parse_days(days, 30)?;
        let tz = self.time_zone(tz).await?;
        let rows =
            repo::learner::history(&self.pool, user_id, &skill_id.to_string(), days, &tz).await?;
        if rows.is_empty()
            && self.engine.skills().get(&skill_id).is_none()
            && !self
                .learner_state(user_id)
                .await?
                .skills
                .contains_key(&skill_id)
        {
            return Err(CoreError::with_detail(
                ErrorCode::NotFound,
                "Unknown skill.",
            ));
        }
        Ok(SkillHistory {
            skill_id,
            points: rows
                .into_iter()
                .map(|(d, p, n)| SkillHistoryPoint {
                    date: date_str(d),
                    p_mastery: p.clamp(0.0, 1.0),
                    attempts: n,
                })
                .collect(),
        })
    }

    /// `GET /v1/progress/activity`.
    pub async fn progress_activity(
        &self,
        user_id: Uuid,
        days: Option<&str>,
        tz: Option<&str>,
    ) -> CoreResult<Activity> {
        let days = parse_days(days, 90)?;
        let tz = self.time_zone(tz).await?;
        let (rows, streak) = tokio::try_join!(
            async {
                repo::activity::days(&self.pool, user_id, &tz, days)
                    .await
                    .map_err(CoreError::from)
            },
            self.streak_for(user_id, &tz),
        )?;
        Ok(Activity {
            days: rows
                .into_iter()
                .map(|(d, n, s)| ActivityDay {
                    date: date_str(d),
                    attempts: n,
                    minutes: (s + 30) / 60,
                })
                .collect(),
            streak,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u8, d: u8) -> Date {
        Date::from_calendar_date(y, time::Month::try_from(m).unwrap(), d).unwrap()
    }

    #[test]
    fn streaks() {
        let t = date(2026, 11, 27);
        let s = streak(&[], t, "UTC");
        assert_eq!(
            (s.current_days, s.best_days, s.practised_today),
            (0, 0, false)
        );
        let days = [
            date(2026, 11, 1),
            date(2026, 11, 2),
            date(2026, 11, 3),
            date(2026, 11, 25),
            date(2026, 11, 26),
        ];
        let s = streak(&days, t, "UTC");
        assert_eq!(
            (s.current_days, s.best_days, s.practised_today),
            (2, 3, false)
        );
        let mut d2 = days.to_vec();
        d2.push(t);
        let s = streak(&d2, t, "Asia/Tokyo");
        assert_eq!(
            (s.current_days, s.best_days, s.practised_today),
            (3, 3, true)
        );
        let s = streak(&days[..3], t, "UTC");
        assert_eq!(s.current_days, 0);
    }

    #[test]
    fn tz_and_days_validation() {
        assert!(tz_shape_ok("UTC"));
        assert!(tz_shape_ok("Asia/Tokyo"));
        assert!(tz_shape_ok("America/Argentina/Buenos_Aires"));
        assert!(tz_shape_ok("Etc/GMT+5"));
        assert!(!tz_shape_ok(""));
        assert!(!tz_shape_ok("Asia/"));
        assert!(!tz_shape_ok("1abc"));
        assert!(!tz_shape_ok("x' OR 1=1"));
        assert_eq!(parse_days(None, 30).unwrap(), 30);
        assert_eq!(parse_days(Some("365"), 30).unwrap(), 365);
        assert!(parse_days(Some("0"), 30).is_err());
        assert!(parse_days(Some("abc"), 30).is_err());
    }
}
