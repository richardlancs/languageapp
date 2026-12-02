//! Placement diagnostic (P2-BE-1 over P2-ENG-4): `POST /v1/placement`,
//! `GET /v1/placement/{id}`, `POST /v1/placement/{id}/answers`.
//!
//! A placement is a session of kind `placement` whose `plan` is the engine's
//! `PlacementState`. Answers are folded in under the row lock (idempotent on
//! `attempt_id`). When the engine says it is done, the provisional learner model
//! becomes the learner's model (`mastery_states`), the profile is marked, and
//! `placement.completed` plus one `mastery.updated` per skill go through the outbox.

use clearspeak_domain::{
    ItemChoice, PlacementNext, PlacementResult, PlacementState, ScoringResult, SessionKind,
    UtteranceStatus,
};
use clearspeak_events::{Event, MasteryUpdated, PlacementCompleted};
use clearspeak_store::repo;
use clearspeak_store::repo::sessions::{NewSession, SessionRow, SessionUpdate};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::engine::item_from_row;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::outbox;
use crate::security::sha256;
use crate::sessions::sanitize;
use crate::views::ItemView;

/// `PlacementAnswerRequest`.
#[derive(Debug, Clone, Deserialize)]
pub struct PlacementAnswerRequest {
    /// The scored attempt.
    pub attempt_id: Uuid,
}

/// `PlacementStep`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacementStepView {
    /// Placement (= session) ID.
    pub placement_id: Uuid,
    /// `in_progress` or `done`.
    pub status: String,
    /// The probe (in progress).
    pub choice: Option<ItemChoice>,
    /// The probe's item (in progress).
    pub item: Option<ItemView>,
    /// Answers so far.
    pub items_answered: u32,
    /// Most answers.
    pub max_items: u32,
    /// The outcome (done).
    pub result: Option<PlacementResult>,
}

fn not_found() -> CoreError {
    CoreError::with_detail(ErrorCode::NotFound, "No such placement.")
}

fn invalid(detail: &str) -> CoreError {
    CoreError::with_detail(ErrorCode::InvalidState, detail)
}

fn state_of(row: &SessionRow) -> CoreResult<PlacementState> {
    let v = row
        .plan
        .clone()
        .ok_or_else(|| CoreError::internal("placement without state"))?;
    serde_json::from_value(v).map_err(CoreError::internal)
}

fn json<T: Serialize>(v: &T) -> CoreResult<serde_json::Value> {
    serde_json::to_value(v).map_err(CoreError::internal)
}

/// What a step computation decided.
enum Step {
    Probe(ItemChoice),
    Done(PlacementResult),
}

impl Core {
    /// `POST /v1/placement`. Resumes an unfinished placement (200); otherwise starts a new one (201).
    pub async fn start_placement(
        &self,
        user_id: Uuid,
        idempotency_key: Option<&str>,
    ) -> CoreResult<(u16, PlacementStepView)> {
        let fp = sha256(b"placement|start");
        self.idempotent_json(user_id, idempotency_key, fp, |placement_id| async move {
            // An open placement resumes where it left off (same probe, same answers) instead of
            // restarting from item 1.
            let open: Option<(Uuid,)> = sqlx::query_as(
                "SELECT id FROM sessions WHERE user_id = $1 AND status = 'active' AND kind = 'placement'
                 ORDER BY started_at DESC LIMIT 1",
            )
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await?;
            if let Some((open_id,)) = open {
                return Ok((200, self.get_placement(user_id, open_id).await?));
            }
            let now = OffsetDateTime::now_utc();
            let learner = self.learner_state(user_id).await?;
            let mut state = self.engine.placement_start(learner, placement_id, now);
            state.placement_id = placement_id;
            let mut tx = self.pool.begin().await?;
            repo::sessions::abandon_active(&mut *tx, user_id, true, now).await?;
            let inserted = repo::sessions::insert(
                &mut *tx,
                &NewSession {
                    id: placement_id,
                    user_id,
                    kind: SessionKind::Placement.as_str(),
                    plan: &json(&state)?,
                    current_choice: None,
                    learner_before: None,
                    started_at: now,
                },
            )
            .await;
            match inserted {
                Ok(_) => {}
                Err(clearspeak_store::StoreError::UniqueViolation(_)) => {
                    return Err(invalid(
                        "Another placement was started at the same time; retry.",
                    ));
                }
                Err(e) => return Err(e.into()),
            }
            let step = self
                .placement_step(&mut tx, user_id, placement_id, &mut state, now)
                .await?;
            tx.commit().await?;
            self.after_step(&step).await;
            Ok((201, self.step_view(&state, step).await?))
        })
        .await
    }

    /// `GET /v1/placement/{id}`.
    pub async fn get_placement(&self, user_id: Uuid, id: Uuid) -> CoreResult<PlacementStepView> {
        let mut tx = self.pool.begin().await?;
        let row = self.lock_placement(&mut tx, user_id, id).await?;
        let mut state = state_of(&row)?;
        if row.status == "completed" {
            tx.rollback().await?;
            return self.done_view(&row, &state);
        }
        let now = OffsetDateTime::now_utc();
        let step = self
            .placement_step(&mut tx, user_id, id, &mut state, now)
            .await?;
        tx.commit().await?;
        self.after_step(&step).await;
        self.step_view(&state, step).await
    }

    /// `POST /v1/placement/{id}/answers`.
    pub async fn answer_placement(
        &self,
        user_id: Uuid,
        id: Uuid,
        req: PlacementAnswerRequest,
    ) -> CoreResult<PlacementStepView> {
        let mut tx = self.pool.begin().await?;
        let row = self.lock_placement(&mut tx, user_id, id).await?;
        let mut state = state_of(&row)?;
        let repeat = state.answers.iter().any(|a| a.attempt_id == req.attempt_id);
        if row.status == "completed" {
            tx.rollback().await?;
            return if repeat {
                self.done_view(&row, &state)
            } else {
                Err(invalid("This placement is finished."))
            };
        }
        let now = OffsetDateTime::now_utc();
        if !repeat {
            let attempt = repo::attempts::get_owned(&mut *tx, req.attempt_id, user_id)
                .await?
                .ok_or_else(|| invalid("No such attempt for this placement."))?;
            if attempt.session_id != Some(id) {
                return Err(invalid("The attempt was not recorded for this placement."));
            }
            if attempt.status != "scored" {
                return Err(invalid(
                    "The attempt is not scored; wait for it or record again.",
                ));
            }
            let pending = state
                .served
                .iter()
                .any(|i| *i == attempt.item_id && state.answers.iter().all(|a| a.item_id != *i));
            if !pending {
                return Err(invalid("The attempt is not for the item currently served."));
            }
            let (result, _): (ScoringResult, _) = repo::attempts::get_result(&mut *tx, attempt.id)
                .await?
                .ok_or_else(|| CoreError::internal("scored attempt without result"))?;
            // Same accept rule as drills and sessions: a take that did not match the target
            // (only part of it, something else, or silence) is not an answer. Without this a
            // one-word take of a sound pair ("bathe / bade") counted as answered here while
            // the same take is asked again everywhere else.
            if result
                .utterance_check
                .as_ref()
                .is_some_and(|c| c.status != UtteranceStatus::Matched)
            {
                return Err(invalid(
                    "The recording did not match the words on screen; record it again.",
                ));
            }
            let item = repo::items::get(&mut *tx, attempt.item_id)
                .await?
                .as_ref()
                .and_then(item_from_row)
                .ok_or_else(|| CoreError::internal("placement item not usable"))?;
            self.engine
                .placement_answer(&mut state, &item, &result, now);
        }
        let step = self
            .placement_step(&mut tx, user_id, id, &mut state, now)
            .await?;
        tx.commit().await?;
        self.after_step(&step).await;
        self.step_view(&state, step).await
    }

    async fn lock_placement(
        &self,
        tx: &mut sqlx::PgConnection,
        user_id: Uuid,
        id: Uuid,
    ) -> CoreResult<SessionRow> {
        let row = repo::sessions::lock_owned(&mut *tx, id, user_id)
            .await?
            .filter(|r| r.kind == SessionKind::Placement.as_str())
            .ok_or_else(not_found)?;
        if row.status == "abandoned" {
            return Err(CoreError::with_detail(
                ErrorCode::NotFound,
                "This placement was replaced by a newer one.",
            ));
        }
        Ok(row)
    }

    /// Ask the engine for the next step and persist it (finishing when done).
    async fn placement_step(
        &self,
        tx: &mut sqlx::PgConnection,
        user_id: Uuid,
        id: Uuid,
        state: &mut PlacementState,
        now: OffsetDateTime,
    ) -> CoreResult<Step> {
        let bank = self.item_bank().await?;
        let step = match self.engine.placement_next(state, &bank, &self.cfg.ui_lang) {
            PlacementNext::Item { choice } if bank.get(choice.item_id).is_some() => {
                Step::Probe(sanitize(choice))
            }
            PlacementNext::Item { .. } => {
                Step::Done(clearspeak_engine::placement::placement_finish(
                    state,
                    self.engine.skills(),
                    self.engine.config(),
                ))
            }
            PlacementNext::Done { result } => Step::Done(result),
        };
        let step = match step {
            Step::Done(mut r) => {
                r.focus_skills.truncate(3);
                Step::Done(r)
            }
            probe => probe,
        };
        match &step {
            Step::Probe(choice) => {
                repo::sessions::update(
                    &mut *tx,
                    id,
                    &SessionUpdate {
                        status: "active",
                        plan: &json(&*state)?,
                        current_choice: Some(&json(choice)?),
                        summary: None,
                        ended_at: None,
                    },
                )
                .await?;
            }
            Step::Done(result) => {
                self.finish_placement(tx, user_id, id, state, result, now)
                    .await?;
            }
        }
        Ok(step)
    }

    async fn finish_placement(
        &self,
        tx: &mut sqlx::PgConnection,
        user_id: Uuid,
        id: Uuid,
        state: &mut PlacementState,
        result: &PlacementResult,
        now: OffsetDateTime,
    ) -> CoreResult<()> {
        repo::learner::lock_user(&mut *tx, user_id).await?;
        state.learner.placement_done = true;
        for s in state.learner.skills.values() {
            let mut s = s.clone();
            s.user_id = user_id;
            repo::learner::upsert_state(&mut *tx, &s).await?;
            repo::learner::upsert_daily(
                &mut *tx,
                user_id,
                &s.skill_id.to_string(),
                now,
                s.p_mastery,
                0,
            )
            .await?;
            outbox::enqueue(
                &mut *tx,
                &Event::MasteryUpdated(MasteryUpdated {
                    user_id,
                    skill_id: s.skill_id.clone(),
                    p_mastery: s.p_mastery,
                    uncertainty: s.uncertainty,
                    stability: s.stability,
                    due_at: s.due_at,
                    cause_id: id,
                    ts: now,
                }),
            )
            .await?;
        }
        repo::learner::set_placement_completed(&mut *tx, user_id, now).await?;
        repo::sessions::update(
            &mut *tx,
            id,
            &SessionUpdate {
                status: "completed",
                plan: &json(&*state)?,
                current_choice: None,
                summary: Some(&json(result)?),
                ended_at: Some(now.max(state.started_at)),
            },
        )
        .await?;
        outbox::enqueue(
            &mut *tx,
            &Event::PlacementCompleted(PlacementCompleted {
                user_id,
                placement_id: id,
                focus_skills: result.focus_skills.clone(),
                items_answered: result.items_answered,
                ts: now,
            }),
        )
        .await?;
        Ok(())
    }

    async fn after_step(&self, step: &Step) {
        if matches!(step, Step::Done(_)) {
            self.flush_outbox_logged().await;
        }
    }

    fn done_view(&self, row: &SessionRow, state: &PlacementState) -> CoreResult<PlacementStepView> {
        let result: PlacementResult = match &row.summary {
            Some(v) => serde_json::from_value(v.clone()).map_err(CoreError::internal)?,
            None => clearspeak_engine::placement::placement_finish(
                state,
                self.engine.skills(),
                self.engine.config(),
            ),
        };
        Ok(PlacementStepView {
            placement_id: row.id,
            status: "done".to_owned(),
            choice: None,
            item: None,
            items_answered: u32::try_from(state.answers.len()).unwrap_or(u32::MAX),
            max_items: u32::from(state.max_items.max(1)),
            result: Some(result),
        })
    }

    async fn step_view(&self, state: &PlacementState, step: Step) -> CoreResult<PlacementStepView> {
        let answered = u32::try_from(state.answers.len()).unwrap_or(u32::MAX);
        let max_items = u32::from(state.max_items.max(1));
        Ok(match step {
            Step::Probe(choice) => PlacementStepView {
                placement_id: state.placement_id,
                status: "in_progress".to_owned(),
                item: Some(self.get_item(choice.item_id).await?),
                choice: Some(choice),
                items_answered: answered,
                max_items,
                result: None,
            },
            Step::Done(mut result) => {
                result.focus_skills.truncate(3);
                PlacementStepView {
                    placement_id: state.placement_id,
                    status: "done".to_owned(),
                    choice: None,
                    item: None,
                    items_answered: answered,
                    max_items,
                    result: Some(result),
                }
            }
        })
    }
}
