//! Engine-planned learning sessions (P2-BE-1): `POST /v1/sessions`,
//! `GET /v1/sessions/{id}`, `GET .../next`, `POST .../skip`, `POST .../end`.
//!
//! The `SessionPlan` lives in `sessions.plan`; the pick being practiced lives in
//! `sessions.current_choice`, so `next` re-serves it until it gets a scored
//! attempt (recorded in the scoring transaction, see `attempts.rs`) or is
//! skipped. Changes take the session row lock. `end` is idempotent: the summary
//! is stored and `session.completed` goes through the outbox once.

use std::str::FromStr;

use clearspeak_domain::{
    ItemChoice, LearnerState, SessionKind, SessionLesson, SessionPlan, SessionStatus, SessionStep,
    SessionSummary, SkillId,
};
use clearspeak_engine::selector;
use clearspeak_events::{Event, SessionCompleted};
use clearspeak_store::repo;
use clearspeak_store::repo::sessions::{NewSession, SessionRow, SessionUpdate};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode, Validator};
use crate::outbox;
use crate::security::sha256;
use crate::views::ItemView;

/// `StartSessionRequest` (raw; validated by [`Core::start_session`]).
#[derive(Debug, Clone, Deserialize)]
pub struct StartSessionRequest {
    /// `practice` or `review`.
    pub kind: String,
    /// Time budget, 60 to 3600 s (default 600).
    #[serde(default)]
    pub time_budget_s: Option<i64>,
    /// Learner-chosen focus (at most 3).
    #[serde(default)]
    pub focus_skills: Option<Vec<String>>,
}

/// `Session` (a `SessionPlan` without `user_id`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionView {
    /// ID.
    pub session_id: Uuid,
    /// Kind.
    pub kind: SessionKind,
    /// Lifecycle.
    pub status: SessionStatus,
    /// Budget, seconds.
    pub time_budget_s: u32,
    /// Item target.
    pub target_items: u16,
    /// Focus skills.
    pub focus_skills: Vec<SkillId>,
    /// Review skills.
    pub review_skills: Vec<SkillId>,
    /// Served steps.
    pub steps: Vec<SessionStep>,
    /// Start.
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    /// End.
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    /// The course lesson this session plays (API 1.4), else `null`.
    #[serde(default)]
    pub lesson: Option<SessionLesson>,
}

impl From<&SessionPlan> for SessionView {
    fn from(p: &SessionPlan) -> Self {
        SessionView {
            session_id: p.session_id,
            kind: p.kind,
            status: p.status,
            time_budget_s: p.time_budget_s,
            target_items: p.target_items,
            focus_skills: p.focus_skills.clone(),
            review_skills: p.review_skills.clone(),
            steps: p.steps.clone(),
            started_at: p.started_at,
            ended_at: p.ended_at,
            lesson: p.lesson.as_ref().map(|l| l.lesson.clone()),
        }
    }
}

/// `SessionNext`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionNextView {
    /// Session.
    pub session_id: Uuid,
    /// True when the session is finished.
    pub done: bool,
    /// The pick.
    pub choice: Option<ItemChoice>,
    /// The item with fresh reference-audio URLs.
    pub item: Option<ItemView>,
    /// Steps answered or skipped.
    pub steps_done: u32,
    /// Item target.
    pub target_items: u16,
    /// Seconds since start.
    pub elapsed_s: u32,
}

/// Clamp engine output to the API's ranges (defensive; the engine owns the values).
pub(crate) fn sanitize(mut c: ItemChoice) -> ItemChoice {
    if c.why.chars().count() > 160 {
        c.why = c.why.chars().take(159).collect::<String>() + "…";
    }
    c.expected_success = if c.expected_success.is_finite() {
        c.expected_success.clamp(0.0, 1.0)
    } else {
        0.5
    };
    c.gain = if c.gain.is_finite() {
        c.gain.max(0.0)
    } else {
        0.0
    };
    c
}

fn not_found() -> CoreError {
    CoreError::with_detail(ErrorCode::NotFound, "No such session.")
}

fn plan_of(row: &SessionRow) -> CoreResult<SessionPlan> {
    let v = row
        .plan
        .clone()
        .ok_or_else(|| CoreError::internal("session without plan"))?;
    serde_json::from_value(v).map_err(CoreError::internal)
}

fn json<T: Serialize>(v: &T) -> CoreResult<serde_json::Value> {
    serde_json::to_value(v).map_err(CoreError::internal)
}

fn secs(d: time::Duration) -> u32 {
    u32::try_from(d.whole_seconds().max(0)).unwrap_or(u32::MAX)
}

impl Core {
    /// `POST /v1/sessions`. Abandons the learner's other active session.
    pub async fn start_session(
        &self,
        user_id: Uuid,
        req: StartSessionRequest,
        idempotency_key: Option<&str>,
    ) -> CoreResult<(u16, SessionView)> {
        let mut v = Validator::default();
        let kind = match req.kind.as_str() {
            "practice" => Some(SessionKind::Practice),
            "review" => Some(SessionKind::Review),
            _ => {
                v.push("/kind", "invalid", "Use practice or review.");
                None
            }
        };
        let budget = match req.time_budget_s {
            None => None,
            Some(b) if (60..=3600).contains(&b) => u32::try_from(b).ok(),
            Some(_) => {
                v.push(
                    "/time_budget_s",
                    "out_of_range",
                    "Must be 60 to 3600 seconds.",
                );
                None
            }
        };
        let mut focus = Vec::new();
        if let Some(fs) = &req.focus_skills {
            if fs.len() > 3 {
                v.push("/focus_skills", "too_many", "At most 3 focus skills.");
            }
            for (i, s) in fs.iter().enumerate() {
                match SkillId::from_str(s) {
                    Ok(id) if !focus.contains(&id) => focus.push(id),
                    Ok(_) => {}
                    Err(_) => v.push(format!("/focus_skills/{i}"), "invalid", "Not a skill ID."),
                }
            }
        }
        v.finish()?;
        let kind = kind.ok_or_else(|| CoreError::internal("validated kind missing"))?;
        let fp = sha256(format!("session|{kind:?}|{budget:?}|{focus:?}").as_bytes());
        self.idempotent_json(user_id, idempotency_key, fp, |session_id| async move {
            let now = OffsetDateTime::now_utc();
            let state = self.learner_state(user_id).await?;
            let mut plan = self.engine.plan_session(&state, kind, session_id, now);
            plan.session_id = session_id;
            plan.user_id = user_id;
            plan.kind = kind;
            plan.status = SessionStatus::Active;
            if let Some(b) = budget {
                plan.time_budget_s = b;
            }
            if !focus.is_empty() {
                plan.focus_skills = focus.clone();
            }
            let mut tx = self.pool.begin().await?;
            repo::sessions::abandon_active(&mut *tx, user_id, false, now).await?;
            let inserted = repo::sessions::insert(
                &mut *tx,
                &NewSession {
                    id: session_id,
                    user_id,
                    kind: kind.as_str(),
                    plan: &json(&plan)?,
                    current_choice: None,
                    learner_before: Some(&json(&state)?),
                    started_at: now,
                },
            )
            .await;
            match inserted {
                Ok(_) => {}
                Err(clearspeak_store::StoreError::UniqueViolation(_)) => {
                    return Err(CoreError::with_detail(
                        ErrorCode::InvalidState,
                        "Another session was started at the same time; retry.",
                    ));
                }
                Err(e) => return Err(e.into()),
            }
            tx.commit().await?;
            Ok((201, SessionView::from(&plan)))
        })
        .await
    }

    /// The learner's open session for this lesson, if there is one.
    pub async fn open_lesson_session(
        &self,
        user_id: Uuid,
        lesson_id: &str,
    ) -> CoreResult<Option<SessionView>> {
        let Some(id) = repo::sessions::active_id(&self.pool, user_id).await? else {
            return Ok(None);
        };
        let row = self.session_row(user_id, id).await?;
        let plan = plan_of(&row)?;
        Ok(plan
            .lesson
            .as_ref()
            .filter(|l| l.lesson.lesson_id == lesson_id)
            .map(|_| SessionView::from(&plan)))
    }

    /// `POST /v1/lessons/{lesson_id}/start`, resuming (200) the learner's open session for the
    /// same lesson instead of abandoning it for a new, empty one (201). Without an open session
    /// for this lesson it is [`Core::start_lesson`].
    pub async fn start_or_resume_lesson(
        &self,
        user_id: Uuid,
        lesson_id: &str,
        idempotency_key: Option<&str>,
    ) -> CoreResult<(u16, SessionView)> {
        if let Some(open) = self.open_lesson_session(user_id, lesson_id).await? {
            return Ok((200, open));
        }
        self.start_lesson(user_id, lesson_id, idempotency_key).await
    }

    async fn session_row(&self, user_id: Uuid, id: Uuid) -> CoreResult<SessionRow> {
        repo::sessions::get_owned(&self.pool, id, user_id)
            .await?
            .filter(|r| r.kind != SessionKind::Placement.as_str())
            .ok_or_else(not_found)
    }

    /// `GET /v1/sessions/{id}`.
    pub async fn get_session(&self, user_id: Uuid, id: Uuid) -> CoreResult<SessionView> {
        let row = self.session_row(user_id, id).await?;
        Ok(SessionView::from(&plan_of(&row)?))
    }

    /// `GET /v1/sessions/{id}/next`.
    pub async fn next_session_item(&self, user_id: Uuid, id: Uuid) -> CoreResult<SessionNextView> {
        // Fast path: a pending pick is re-served without a lock.
        let row = self.session_row(user_id, id).await?;
        if row.status != "active" {
            return Err(inactive());
        }
        if let Some(c) = &row.current_choice {
            let choice: ItemChoice =
                serde_json::from_value(c.clone()).map_err(CoreError::internal)?;
            return self.next_view(&plan_of(&row)?, Some(choice)).await;
        }
        self.advance(user_id, id, false).await
    }

    /// `POST /v1/sessions/{id}/skip`.
    pub async fn skip_session_item(&self, user_id: Uuid, id: Uuid) -> CoreResult<SessionNextView> {
        self.advance(user_id, id, true).await
    }

    /// Under the row lock: optionally skip the pending step, then re-serve or pick.
    async fn advance(&self, user_id: Uuid, id: Uuid, skip: bool) -> CoreResult<SessionNextView> {
        let mut tx = self.pool.begin().await?;
        let row = repo::sessions::lock_owned(&mut *tx, id, user_id)
            .await?
            .filter(|r| r.kind != SessionKind::Placement.as_str())
            .ok_or_else(not_found)?;
        if row.status != "active" {
            return Err(inactive());
        }
        let mut plan = plan_of(&row)?;
        let mut current: Option<ItemChoice> = match &row.current_choice {
            Some(c) => Some(serde_json::from_value(c.clone()).map_err(CoreError::internal)?),
            None => None,
        };
        let mut changed = false;
        if skip && selector::record_skip(&mut plan) {
            current = None;
            changed = true;
        }
        let now = OffsetDateTime::now_utc();
        if current.is_none() && !selector::is_finished(&plan, now) {
            let bank = self.item_bank().await?;
            let pick = match &plan.lesson {
                // A lesson serves its planned queue in order: the first entry not served yet
                // (items gone from the bank are passed over).
                Some(lp) => lp
                    .queue
                    .iter()
                    .filter(|c| plan.steps.iter().all(|s| s.item_id != c.item_id))
                    .find(|c| bank.get(c.item_id).is_some())
                    .cloned()
                    .map(sanitize),
                None => {
                    let state = self.learner_state_in(&mut tx, user_id).await?;
                    self.engine
                        .next_item(&state, &plan, &bank, &self.cfg.ui_lang)
                        .map(sanitize)
                        .filter(|c| bank.get(c.item_id).is_some())
                }
            };
            if let Some(choice) = pick {
                selector::record_served(&mut plan, &choice, now);
                current = Some(choice);
                changed = true;
            }
        }
        if changed {
            let cur = current.as_ref().map(json).transpose()?;
            repo::sessions::update(
                &mut *tx,
                id,
                &SessionUpdate {
                    status: "active",
                    plan: &json(&plan)?,
                    current_choice: cur.as_ref(),
                    summary: None,
                    ended_at: None,
                },
            )
            .await?;
        }
        tx.commit().await?;
        self.next_view(&plan, current).await
    }

    async fn next_view(
        &self,
        plan: &SessionPlan,
        choice: Option<ItemChoice>,
    ) -> CoreResult<SessionNextView> {
        let item = match &choice {
            Some(c) => Some(self.get_item(c.item_id).await?),
            None => None,
        };
        let steps_done = plan
            .steps
            .iter()
            .filter(|s| s.attempt_id.is_some() || s.skipped)
            .count();
        Ok(SessionNextView {
            session_id: plan.session_id,
            done: choice.is_none(),
            choice,
            item,
            steps_done: u32::try_from(steps_done).unwrap_or(u32::MAX),
            target_items: plan.target_items,
            elapsed_s: secs(OffsetDateTime::now_utc() - plan.started_at),
        })
    }

    /// `POST /v1/sessions/{id}/end`. Idempotent.
    pub async fn end_session(&self, user_id: Uuid, id: Uuid) -> CoreResult<SessionSummary> {
        let mut tx = self.pool.begin().await?;
        let row = repo::sessions::lock_owned(&mut *tx, id, user_id)
            .await?
            .filter(|r| r.kind != SessionKind::Placement.as_str())
            .ok_or_else(not_found)?;
        if let Some(s) = &row.summary {
            tx.rollback().await?;
            return serde_json::from_value(s.clone()).map_err(CoreError::internal);
        }
        let now = OffsetDateTime::now_utc();
        let mut plan = plan_of(&row)?;
        let was_active = row.status == "active";
        if was_active {
            plan.status = SessionStatus::Completed;
            plan.ended_at = Some(now.max(plan.started_at));
        }
        let before: LearnerState = match &row.learner_before {
            Some(v) => serde_json::from_value(v.clone()).map_err(CoreError::internal)?,
            None => LearnerState::new(user_id, None, None, plan.started_at),
        };
        let after = self.learner_state_in(&mut tx, user_id).await?;
        let mut summary = self.engine.summarize(&plan, &before, &after, now);
        summary.streak = self.streak_change(user_id, id).await;
        if let Some(lp) = &plan.lesson {
            let outcome = self
                .finish_lesson(&mut tx, user_id, &plan, lp, was_active, now)
                .await?;
            // Nothing was saved (no spoken take scored above 0): no streak credit.
            if !outcome.completed
                && outcome.score_0_100.is_none_or(|s| s == 0)
                && let Some(st) = summary.streak.as_mut()
            {
                st.after_days = st.before_days;
                st.increased = false;
            }
            summary.lesson = Some(outcome);
        }
        let status = if was_active {
            "completed"
        } else {
            row.status.as_str()
        };
        repo::sessions::update(
            &mut *tx,
            id,
            &SessionUpdate {
                status,
                plan: &json(&plan)?,
                current_choice: None,
                summary: Some(&json(&summary)?),
                ended_at: plan.ended_at.or(Some(now.max(plan.started_at))),
            },
        )
        .await?;
        if was_active {
            outbox::enqueue(
                &mut *tx,
                &Event::SessionCompleted(SessionCompleted {
                    user_id,
                    session_id: id,
                    kind: plan.kind,
                    items: summary.items_completed,
                    duration_s: summary.duration_s,
                    average_overall_0_100: summary.average_overall_0_100,
                    ts: now,
                }),
            )
            .await?;
        }
        tx.commit().await?;
        if was_active {
            self.flush_outbox_logged().await;
        }
        Ok(summary)
    }

    /// In the scoring transaction: attach a scored attempt to its session step.
    pub(crate) async fn record_session_result(
        conn: &mut sqlx::PgConnection,
        session_id: Uuid,
        user_id: Uuid,
        item_id: Uuid,
        attempt_id: Uuid,
        overall: u8,
    ) -> CoreResult<()> {
        let Some(row) = repo::sessions::lock_owned(&mut *conn, session_id, user_id).await? else {
            return Ok(());
        };
        if row.status != "active" || row.kind == SessionKind::Placement.as_str() {
            return Ok(());
        }
        let mut plan = plan_of(&row)?;
        if !selector::record_result(&mut plan, item_id, attempt_id, overall) {
            return Ok(());
        }
        let pending_still: Option<serde_json::Value> = row.current_choice.filter(|c| {
            c.get("item_id").and_then(|v| v.as_str()) != Some(item_id.to_string().as_str())
        });
        repo::sessions::update(
            &mut *conn,
            session_id,
            &SessionUpdate {
                status: "active",
                plan: &json(&plan)?,
                current_choice: pending_still.as_ref(),
                summary: None,
                ended_at: None,
            },
        )
        .await?;
        Ok(())
    }
}

fn inactive() -> CoreError {
    CoreError::with_detail(ErrorCode::InvalidState, "This session has ended.")
}
