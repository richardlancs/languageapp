//! Streak reminders (Phase 4, interface 3; P5-UX-8 "reminder only when at risk").
//!
//! [`Core::run_reminders`] is idempotent and meant to run every minute or so. A learner is
//! reminded when all of these hold: they opted in (`/v1/me/reminders`), they have a device,
//! their local time is within the reminder window after their chosen time (there are no
//! separate quiet hours: nothing goes out outside that window), their streak is alive
//! (`current_days > 0`) and they have not practiced on that local date
//! ([`streak_at_risk`]), and no reminder went out for their local date. The day's reminder is claimed in
//! `reminder_log` before sending, so it is at most once a day even with several gateway
//! processes or a crash mid-send.

use std::sync::Arc;

use clearspeak_store::repo;
use time::OffsetDateTime;

use crate::Core;
use crate::devices::push_target;
use crate::error::CoreResult;
use crate::progress::{Streak, practice_days, streak};
use crate::push::{PushError, PushMessage};

/// What one [`Core::run_reminders`] pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReminderRun {
    /// Opted-in learners whose time had come and who had no reminder today.
    pub considered: u32,
    /// Learners whose streak is not at risk: no streak, or already practiced that day
    /// (not marked, so a later pass the same day can still decide again).
    pub not_at_risk: u32,
    /// Learners reminded (claimed for the day).
    pub reminded: u32,
    /// Devices that accepted a message.
    pub delivered: u32,
    /// Devices removed because the push service said they are gone.
    pub removed: u32,
}

/// Whether a reminder may go out: the streak is alive and the day has no scored take yet.
pub fn streak_at_risk(s: &Streak) -> bool {
    s.current_days > 0 && !s.practised_today
}

/// Title and body for a locale; `days` is the streak that one sentence today keeps.
pub fn reminder_text(locale: &str, days: u32) -> (String, String) {
    let n = days;
    match locale {
        "zh-Hans" => (
            "该练习了".into(),
            format!("今天说一句，就能保持连续 {n} 天的记录。"),
        ),
        "zh-Hant" => (
            "該練習了".into(),
            format!("今天說一句，就能保持連續 {n} 天的紀錄。"),
        ),
        "ja" => (
            "練習の時間です".into(),
            format!("今日ひと文話すだけで、{n}日連続の記録が続きます。"),
        ),
        "ko" => (
            "연습할 시간이에요".into(),
            format!("오늘 한 문장만 연습해도 {n}일 연속 기록이 이어져요."),
        ),
        "vi" => (
            "Đến giờ luyện tập".into(),
            format!("Chỉ cần một câu hôm nay để giữ chuỗi {n} ngày."),
        ),
        "hi" => (
            "अभ्यास का समय".into(),
            format!("आज बस एक वाक्य बोलें और अपनी {n} दिन की लय बनाए रखें।"),
        ),
        _ => (
            "Time to practice".into(),
            format!("One sentence today keeps your {n}-day streak going."),
        ),
    }
}

impl Core {
    /// Send due reminders as of `now`.
    pub async fn run_reminders(self: &Arc<Self>, now: OffsetDateTime) -> CoreResult<ReminderRun> {
        let window = i32::try_from(self.cfg.reminder_window.as_secs() / 60).unwrap_or(180);
        let mut out = ReminderRun::default();
        for c in repo::mobile::reminder_candidates(&self.pool, now, window).await? {
            out.considered += 1;
            // The streak as of the local date the reminder belongs to.
            let (_, days, items) =
                repo::activity::streak_inputs(&self.pool, c.user_id, &c.tz).await?;
            let s = streak(&practice_days(days, items), c.local_date, &c.tz);
            if !streak_at_risk(&s) {
                out.not_at_risk += 1;
                continue;
            }
            let state = self.learner_state(c.user_id).await?;
            let due = u32::try_from(self.engine.due_skills(&state, now).len()).unwrap_or(u32::MAX);
            if !repo::mobile::reminder_claim(
                &self.pool,
                c.user_id,
                c.local_date,
                i32::try_from(due).unwrap_or(i32::MAX),
            )
            .await?
            {
                continue;
            }
            out.reminded += 1;
            let mut delivered = 0;
            for d in repo::mobile::devices_for(&self.pool, c.user_id).await? {
                let Some(target) = push_target(&d) else {
                    continue;
                };
                let (title, body) = reminder_text(&d.locale, s.current_days);
                let msg = PushMessage {
                    title,
                    body,
                    url: "/today".to_owned(),
                    tag: "clearspeak-streak".to_owned(),
                    due_count: due,
                };
                match self.p4.push.for_target(&target).send(&target, &msg).await {
                    Ok(()) => delivered += 1,
                    Err(PushError::Gone) => {
                        repo::mobile::device_remove(&self.pool, d.id).await?;
                        out.removed += 1;
                    }
                    Err(e) => {
                        tracing::warn!(user_id = %c.user_id, device = %d.id, platform = %d.platform, error = %e, "reminder push failed");
                    }
                }
            }
            out.delivered += delivered;
            repo::mobile::reminder_delivered(
                &self.pool,
                c.user_id,
                c.local_date,
                i32::try_from(delivered).unwrap_or(0),
            )
            .await?;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(current_days: u32, practised_today: bool) -> Streak {
        Streak {
            current_days,
            best_days: current_days,
            practised_today,
            timezone: "UTC".into(),
            freeze_used_this_week: false,
            freeze_covered_yesterday: false,
            repair_needed_today: false,
            at_risk: current_days > 0 && !practised_today,
        }
    }

    #[test]
    fn only_an_alive_streak_without_practice_today_is_at_risk() {
        assert!(streak_at_risk(&s(3, false)));
        assert!(!streak_at_risk(&s(3, true)), "practiced today");
        assert!(!streak_at_risk(&s(0, false)), "no streak");
    }

    #[test]
    fn reminder_text_names_the_streak_in_every_locale() {
        for l in ["en", "zh-Hans", "zh-Hant", "ja", "ko", "vi", "hi"] {
            let (title, body) = reminder_text(l, 5);
            assert!(!title.is_empty() && body.contains('5'), "{l}: {body}");
        }
    }
}
