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

/// `Streak` (P5-UX-8 rules, see `docs/runbooks/ux-8-streak.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Streak {
    /// Practice days in the current streak (alive if it ends today or is still
    /// repairable today); missed days covered by a freeze or a repair keep it alive
    /// but are not counted.
    pub current_days: u32,
    /// Longest streak, counted the same way.
    pub best_days: u32,
    /// At least one scored take today.
    pub practiced_today: bool,
    /// Zone used.
    pub timezone: String,
    /// The automatic freeze of the current ISO week has been used.
    pub freeze_used_this_week: bool,
    /// Yesterday was missed and the week's freeze covered it.
    pub freeze_covered_yesterday: bool,
    /// Yesterday was missed with no freeze left: takes on 2 different items today
    /// repair it.
    pub repair_needed_today: bool,
    /// The streak is alive and today is not done yet (no take today, or a repair
    /// still needs a second item).
    pub at_risk: bool,
}

/// Distinct items with a scored take on the day after a missed day that repair it.
pub const REPAIR_ITEMS: u32 = 2;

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
    /// Recording quality of the most recent takes (dashboard plan P1-7).
    pub recent_recordings: RecentRecordings,
}

/// How many of the learner's latest takes were too noisy to judge well. Today
/// shows a hint when several were, so learners don't read engine errors in a noisy
/// room as their own decline (`engine-research/04-recording-conditions.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RecentRecordings {
    /// Takes looked at (at most [`RECENT_TAKES`]).
    pub checked: u32,
    /// Of those, takes with a low SNR estimate or many unjudged phones.
    pub noisy: u32,
}

/// Takes looked at for [`RecentRecordings`].
pub const RECENT_TAKES: i64 = 5;
/// Below this estimated SNR (dB) the quality gate starts to withhold verdicts
/// (`engine-research/05-quality-gate.md`: severity ramps from 15 dB to 5 dB).
pub const NOISY_SNR_DB: f64 = 15.0;
/// A take with at least this share of unjudged phones counts as noisy.
pub const NOISY_UNJUDGED_SHARE: f64 = 0.2;

/// Count noisy takes from `(snr_db, unjudged phones, all phones)` rows.
pub fn recent_recordings(rows: &[(Option<f64>, i32, i32)]) -> RecentRecordings {
    let noisy = rows
        .iter()
        .filter(|(snr, unjudged, all)| {
            let low_snr = snr.is_some_and(|s| s.is_finite() && s < NOISY_SNR_DB);
            let gated = *all > 0 && f64::from(*unjudged) / f64::from(*all) >= NOISY_UNJUDGED_SHARE;
            low_snr || gated
        })
        .count();
    RecentRecordings {
        checked: u32::try_from(rows.len()).unwrap_or(u32::MAX),
        noisy: u32::try_from(noisy).unwrap_or(u32::MAX),
    }
}

/// One recent read-aloud take (`GET /v1/me/recent-attempts`, dashboard plan P2-10).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecentAttempt {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Item read (the result page is `/practice/{item_id}/result/{attempt_id}`).
    pub item_id: Uuid,
    /// What was read.
    pub text: String,
    /// When it was scored.
    #[serde(with = "time::serde::rfc3339")]
    pub scored_at: OffsetDateTime,
    /// Overall score.
    pub overall_0_100: u8,
    /// Sounds the engine judged (not withheld as unsure).
    pub sounds_judged: u32,
    /// Of those, sounds judged close (accented).
    pub sounds_close: u32,
    /// Of those, sounds judged different (wrong).
    pub sounds_different: u32,
}

/// `RecentAttemptList`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecentAttemptList {
    /// Newest first.
    pub attempts: Vec<RecentAttempt>,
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

/// How the missed days between two practice days (or between the last practice day
/// and today) are covered.
enum Bridge {
    /// Every missed day is covered by a freeze (or there are none).
    Covered(Vec<Date>),
    /// Every missed day but the last is covered by a freeze; the last one (the day
    /// before `to`) needs a repair on `to`.
    NeedsRepair(Vec<Date>),
    /// A missed day has neither.
    Broken,
}

fn iso_week(d: Date) -> (i32, u8) {
    let (y, w, _) = d.to_iso_week_date();
    (y, w)
}

/// Missed days strictly between `from` and `to`. A freeze is used first (one per ISO
/// week, automatic); only the day right before `to` can be repaired instead.
fn bridge(from: Date, to: Date, used: &BTreeMap<(i32, u8), Date>) -> Bridge {
    let mut frozen = Vec::new();
    let mut weeks: Vec<(i32, u8)> = Vec::new();
    let mut d = from.next_day();
    while let Some(m) = d.filter(|m| *m < to) {
        let w = iso_week(m);
        if !used.contains_key(&w) && !weeks.contains(&w) {
            weeks.push(w);
            frozen.push(m);
        } else if m.next_day() == Some(to) {
            return Bridge::NeedsRepair(frozen);
        } else {
            return Bridge::Broken;
        }
        d = m.next_day();
    }
    Bridge::Covered(frozen)
}

/// Current and best streak from sorted distinct practice days, each with the number of
/// distinct items that got a scored take that day. Rules (D-UX-4):
///
/// 1. A day counts when it has at least one scored take.
/// 2. A missed day inside a streak is covered by the automatic freeze of its ISO week
///    (one per week, used on the first missed day of that week).
/// 3. A missed day with no freeze left is repaired when the next day has scored takes on
///    at least [`REPAIR_ITEMS`] different items.
/// 4. Any other missed day ends the streak. Today is never missed: it is still open.
pub fn streak(days: &[(Date, u32)], today: Date, tz: &str) -> Streak {
    let mut used: BTreeMap<(i32, u8), Date> = BTreeMap::new();
    let mut best = 0u32;
    let mut run = 0u32;
    let mut prev: Option<Date> = None;
    let mut repair_pending = false;
    for &(d, items) in days.iter().filter(|(d, _)| *d <= today) {
        let keep = match prev {
            None => None,
            Some(p) => match bridge(p, d, &used) {
                Bridge::Covered(f) => Some(f),
                Bridge::NeedsRepair(f) if items >= REPAIR_ITEMS => Some(f),
                // Today is still open: a second item later today repairs it.
                Bridge::NeedsRepair(f) if d == today => {
                    repair_pending = true;
                    Some(f)
                }
                Bridge::NeedsRepair(_) | Bridge::Broken => None,
            },
        };
        run = match keep {
            Some(frozen) => {
                for f in frozen {
                    used.insert(iso_week(f), f);
                }
                run + 1
            }
            None => 1,
        };
        best = best.max(run);
        prev = Some(d);
    }
    let practiced_today = prev == Some(today);
    let mut current = 0;
    let mut repair_needed_today = repair_pending;
    if let Some(last) = prev {
        if last == today {
            current = run;
        } else {
            match bridge(last, today, &used) {
                Bridge::Covered(f) => {
                    for m in f {
                        used.insert(iso_week(m), m);
                    }
                    current = run;
                }
                Bridge::NeedsRepair(f) => {
                    for m in f {
                        used.insert(iso_week(m), m);
                    }
                    current = run;
                    repair_needed_today = true;
                }
                Bridge::Broken => {}
            }
        }
    }
    let alive = current > 0;
    let yesterday = today.previous_day();
    Streak {
        current_days: current,
        best_days: best,
        practiced_today,
        timezone: tz.to_owned(),
        freeze_used_this_week: alive && used.contains_key(&iso_week(today)),
        freeze_covered_yesterday: alive
            && yesterday.is_some_and(|y| used.get(&iso_week(y)) == Some(&y)),
        repair_needed_today: alive && repair_needed_today,
        at_risk: alive && (!practiced_today || repair_needed_today),
    }
}

/// Zip the two arrays from [`repo::activity::streak_inputs`].
pub(crate) fn practice_days(days: Vec<Date>, items: Vec<i64>) -> Vec<(Date, u32)> {
    days.into_iter()
        .zip(items.into_iter().chain(std::iter::repeat(1)))
        .map(|(d, n)| (d, u32::try_from(n).unwrap_or(1).max(1)))
        .collect()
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
        let (today, days, items) = repo::activity::streak_inputs(&self.pool, user_id, tz).await?;
        Ok(streak(&practice_days(days, items), today, tz))
    }

    /// `GET /v1/progress/summary`.
    pub async fn progress_summary(
        &self,
        user_id: Uuid,
        tz: Option<&str>,
    ) -> CoreResult<ProgressSummary> {
        let tz = self.time_zone(tz).await?;
        // Independent reads run concurrently: latency is the slowest, not the sum.
        let (numbers, streak, days7, state, active_session_id, quality) = tokio::try_join!(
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
            async {
                repo::attempts::recent_quality(&self.pool, user_id, RECENT_TAKES)
                    .await
                    .map_err(CoreError::from)
            },
        )?;
        let (total, week, avg) = numbers;
        let seconds: i64 = days7.iter().map(|d| d.2).sum();
        let now = OffsetDateTime::now_utc();
        let mut focus = self.focus_skills_for(user_id, &state, 3).await?;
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
            recent_recordings: recent_recordings(&quality),
        })
    }

    /// `GET /v1/me/recent-attempts?limit=` (1-10, default 3).
    pub async fn recent_attempts(
        &self,
        user_id: Uuid,
        limit: Option<&str>,
    ) -> CoreResult<RecentAttemptList> {
        let n = match limit {
            None => 3,
            Some(v) => v
                .parse::<i64>()
                .ok()
                .filter(|n| (1..=10).contains(n))
                .ok_or_else(|| {
                    CoreError::with_detail(ErrorCode::BadRequest, "limit must be 1 to 10.")
                })?,
        };
        let rows = repo::attempts::recent_read_aloud(&self.pool, user_id, n).await?;
        let count = |v: i32| u32::try_from(v.max(0)).unwrap_or(0);
        Ok(RecentAttemptList {
            attempts: rows
                .into_iter()
                .map(|r| RecentAttempt {
                    attempt_id: r.attempt_id,
                    item_id: r.item_id,
                    text: r.text,
                    scored_at: r.scored_at,
                    overall_0_100: u8::try_from(r.overall_score.clamp(0, 100)).unwrap_or(0),
                    sounds_judged: count(r.judged),
                    sounds_close: count(r.accented),
                    sounds_different: count(r.wrong),
                })
                .collect(),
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
        for f in self.focus_skills_for(user_id, &state, 3).await? {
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

    #[test]
    fn recent_recordings_counts_low_snr_or_mostly_unjudged_takes() {
        let r = super::recent_recordings(&[
            (Some(32.0), 0, 10), // clean
            (Some(11.0), 0, 10), // low SNR
            (Some(30.0), 3, 10), // 30% unjudged (quality gate)
            (Some(30.0), 1, 10), // 10% unjudged: fine
            (None, 0, 0),        // no estimate, no phones
        ]);
        assert_eq!(
            r,
            super::RecentRecordings {
                checked: 5,
                noisy: 2
            }
        );
        assert_eq!(
            super::recent_recordings(&[]),
            super::RecentRecordings {
                checked: 0,
                noisy: 0
            }
        );
    }

    use super::*;

    fn date(y: i32, m: u8, d: u8) -> Date {
        Date::from_calendar_date(y, time::Month::try_from(m).unwrap(), d).unwrap()
    }

    fn ones(days: &[Date]) -> Vec<(Date, u32)> {
        days.iter().map(|&d| (d, 1)).collect()
    }

    #[test]
    fn streaks() {
        let t = date(2026, 11, 27);
        let s = streak(&[], t, "UTC");
        assert_eq!(
            (s.current_days, s.best_days, s.practiced_today, s.at_risk),
            (0, 0, false, false)
        );
        let days = [
            date(2026, 11, 1),
            date(2026, 11, 2),
            date(2026, 11, 3),
            date(2026, 11, 25),
            date(2026, 11, 26),
        ];
        let s = streak(&ones(&days), t, "UTC");
        assert_eq!(
            (s.current_days, s.best_days, s.practiced_today, s.at_risk),
            (2, 3, false, true)
        );
        let mut d2 = days.to_vec();
        d2.push(t);
        let s = streak(&ones(&d2), t, "Asia/Tokyo");
        assert_eq!(
            (s.current_days, s.best_days, s.practiced_today, s.at_risk),
            (3, 3, true, false)
        );
        let s = streak(&ones(&days[..3]), t, "UTC");
        assert_eq!((s.current_days, s.at_risk), (0, false));
        // Days after `today` (a zone mismatch) are ignored.
        let s = streak(&ones(&[date(2026, 11, 28)]), t, "UTC");
        assert_eq!(s.current_days, 0);
    }

    // 2026-11-23 is a Monday; ISO week 48 runs to Sunday 2026-11-29.

    #[test]
    fn a_freeze_covers_one_missed_day_a_week() {
        let days = ones(&[date(2026, 11, 23), date(2026, 11, 24), date(2026, 11, 26)]);
        let s = streak(&days, date(2026, 11, 26), "UTC");
        assert_eq!(s.current_days, 3);
        assert!(s.freeze_used_this_week && s.freeze_covered_yesterday);
        assert!(!s.at_risk && !s.repair_needed_today);
        // The next day the freeze is still used, but it did not cover yesterday.
        let s = streak(&days, date(2026, 11, 27), "UTC");
        assert_eq!(s.current_days, 3);
        assert!(s.freeze_used_this_week && !s.freeze_covered_yesterday && s.at_risk);
        // A new ISO week has a new freeze.
        let s = streak(&days, date(2026, 11, 30), "UTC");
        assert_eq!(s.current_days, 0, "27, 28 and 29 missed");
        let days = ones(&[date(2026, 11, 28), date(2026, 12, 1)]);
        let s = streak(&days, date(2026, 12, 1), "UTC");
        assert_eq!(
            s.current_days, 2,
            "Sunday (week 48) and Monday (week 49) frozen"
        );
        assert!(s.freeze_used_this_week && s.freeze_covered_yesterday);
    }

    #[test]
    fn a_second_missed_day_is_repaired_by_two_items_the_next_day() {
        // 24 is frozen; 26 is missed with no freeze left.
        let base = [(date(2026, 11, 23), 1), (date(2026, 11, 25), 1)];
        let with = |extra: &[(Date, u32)]| {
            let mut v = base.to_vec();
            v.extend_from_slice(extra);
            v
        };
        // One item on 27: not repaired, the streak restarts on 27.
        let s = streak(&with(&[(date(2026, 11, 27), 1)]), date(2026, 11, 28), "UTC");
        assert_eq!((s.current_days, s.best_days), (1, 2));
        // Two items on 27: repaired.
        let s = streak(&with(&[(date(2026, 11, 27), 2)]), date(2026, 11, 28), "UTC");
        assert_eq!((s.current_days, s.best_days), (3, 3));
        assert!(s.at_risk && !s.repair_needed_today);
        // On 27 itself the repair is open until the day ends.
        let s = streak(&with(&[]), date(2026, 11, 27), "UTC");
        assert_eq!(s.current_days, 2);
        assert!(s.repair_needed_today && s.at_risk && !s.practiced_today);
        let s = streak(&with(&[(date(2026, 11, 27), 1)]), date(2026, 11, 27), "UTC");
        assert_eq!(s.current_days, 3);
        assert!(s.repair_needed_today && s.at_risk && s.practiced_today);
        let s = streak(&with(&[(date(2026, 11, 27), 2)]), date(2026, 11, 27), "UTC");
        assert_eq!(s.current_days, 3);
        assert!(!s.repair_needed_today && !s.at_risk);
    }

    #[test]
    fn two_uncovered_missed_days_reset_the_streak() {
        let days = ones(&[date(2026, 11, 23)]);
        // 24 frozen, 25 repairable today.
        let s = streak(&days, date(2026, 11, 26), "UTC");
        assert_eq!(s.current_days, 1);
        assert!(s.repair_needed_today);
        // 24 frozen, 25 and 26 not covered.
        let s = streak(&days, date(2026, 11, 27), "UTC");
        assert_eq!((s.current_days, s.best_days, s.at_risk), (0, 1, false));
        assert!(!s.freeze_used_this_week);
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
