//! Review reminders (Phase 4, interface 3).
//!
//! [`Core::run_reminders`] is idempotent and meant to run every minute or so. A learner is
//! reminded when all of these hold: they opted in (`/v1/me/reminders`), they have a device,
//! their local time is within the reminder window after their chosen time, skills are due,
//! and no reminder went out for their local date. The day's reminder is claimed in
//! `reminder_log` before sending, so it is at most once a day even with several gateway
//! processes or a crash mid-send.

use std::sync::Arc;

use clearspeak_store::repo;
use time::OffsetDateTime;

use crate::Core;
use crate::devices::push_target;
use crate::error::CoreResult;
use crate::push::{PushError, PushMessage};

/// What one [`Core::run_reminders`] pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReminderRun {
    /// Opted-in learners whose time had come and who had no reminder today.
    pub considered: u32,
    /// Learners with nothing due (not marked, so a later pass can still remind them).
    pub nothing_due: u32,
    /// Learners reminded (claimed for the day).
    pub reminded: u32,
    /// Devices that accepted a message.
    pub delivered: u32,
    /// Devices removed because the push service said they are gone.
    pub removed: u32,
}

/// Title and body for a locale.
pub fn reminder_text(locale: &str, due: u32) -> (String, String) {
    let n = due;
    match locale {
        "zh-Hans" => ("该练习了".into(), format!("有 {n} 项技能待复习。")),
        "zh-Hant" => ("該練習了".into(), format!("有 {n} 項技能待複習。")),
        "ja" => (
            "練習の時間です".into(),
            format!("復習できるスキルが{n}件あります。"),
        ),
        "ko" => (
            "연습할 시간이에요".into(),
            format!("복습할 기술이 {n}개 있어요."),
        ),
        "vi" => (
            "Đến giờ luyện tập".into(),
            format!("Có {n} kỹ năng cần ôn tập."),
        ),
        "hi" => (
            "अभ्यास का समय".into(),
            format!("{n} कौशल दोहराने के लिए तैयार हैं।"),
        ),
        _ => (
            "Time to practice".into(),
            if n == 1 {
                "1 skill is ready for review.".into()
            } else {
                format!("{n} skills are ready for review.")
            },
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
            let state = self.learner_state(c.user_id).await?;
            let due = u32::try_from(self.engine.due_skills(&state, now).len()).unwrap_or(u32::MAX);
            if due == 0 {
                out.nothing_due += 1;
                continue;
            }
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
                let (title, body) = reminder_text(&d.locale, due);
                let msg = PushMessage {
                    title,
                    body,
                    url: "/review".to_owned(),
                    tag: "clearspeak-review".to_owned(),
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
