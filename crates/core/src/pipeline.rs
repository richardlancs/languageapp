//! Event consumers (P2-BE-2).
//!
//! - [`LearnerConsumer`] (`engine-learner`, `attempt.scored`): folds a scored
//!   attempt into the learner model through the engine and emits one
//!   `mastery.updated` per touched skill. Exactly-once in effect: the
//!   `processed_events` row, the evidence, the new states and the outbox rows
//!   are written in one transaction, so a redelivered event is a no-op.
//! - [`AnalyticsSink`] (`analytics-sink`, all subjects): copies events of users
//!   with the `analytics` consent into `analytics_events` (idempotent on the
//!   dedupe key; local stand-in for ClickHouse).
//!
//! Handlers hold a weak reference to the [`Core`], so the bus they are
//! registered on does not keep the core alive.

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use clearspeak_domain::{EvidenceSource, MasteryState, SessionKind};
use clearspeak_events::{
    AttemptScored, Event, EventHandler, HandleError, MasteryUpdated, jetstream, subjects,
};
use clearspeak_store::repo;
use time::OffsetDateTime;

use crate::Core;
use crate::engine::item_from_row;
use crate::error::CoreResult;
use crate::outbox;

/// What applying an `attempt.scored` did.
#[derive(Debug, Clone, PartialEq)]
pub enum Applied {
    /// Already processed (redelivery or replay): nothing changed.
    Duplicate,
    /// Not learner-model input (placement attempt, unknown or unscored attempt).
    Skipped(&'static str),
    /// Folded in; the new state of each touched skill.
    Updated(Vec<MasteryState>),
}

impl Core {
    /// Fold one `attempt.scored` into the learner model (idempotent on the event's
    /// dedupe key). Used by [`LearnerConsumer`]; public for tests and replays.
    pub async fn apply_attempt_scored(&self, e: &AttemptScored) -> CoreResult<Applied> {
        let key = Event::AttemptScored(e.clone()).dedupe_key();
        let mut tx = self.pool.begin().await?;
        if !repo::outbox::mark_processed(&mut *tx, jetstream::CONSUMER_ENGINE, &key).await? {
            tx.rollback().await?;
            return Ok(Applied::Duplicate);
        }
        repo::learner::lock_user(&mut *tx, e.user_id).await?;
        let applied = self.fold_attempt(&mut tx, e).await?;
        let Applied::Updated(states) = &applied else {
            tx.commit().await?;
            return Ok(applied);
        };
        let now = OffsetDateTime::now_utc();
        for s in states {
            outbox::enqueue(
                &mut *tx,
                &Event::MasteryUpdated(MasteryUpdated {
                    user_id: e.user_id,
                    skill_id: s.skill_id.clone(),
                    p_mastery: s.p_mastery,
                    uncertainty: s.uncertainty,
                    stability: s.stability,
                    due_at: s.due_at,
                    cause_id: e.attempt_id,
                    ts: now,
                }),
            )
            .await?;
        }
        tx.commit().await?;
        self.flush_outbox_logged().await;
        Ok(applied)
    }

    async fn fold_attempt(
        &self,
        tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
        e: &AttemptScored,
    ) -> CoreResult<Applied> {
        let Some(attempt) = repo::attempts::get(&mut **tx, e.attempt_id).await? else {
            return Ok(Applied::Skipped("attempt not found"));
        };
        if attempt.user_id != e.user_id || attempt.status != "scored" {
            return Ok(Applied::Skipped("attempt not scored for this user"));
        }
        if let Some(sid) = attempt.session_id {
            let kind: Option<(String,)> = sqlx::query_as("SELECT kind FROM sessions WHERE id = $1")
                .bind(sid)
                .fetch_optional(&mut **tx)
                .await?;
            if kind.is_some_and(|(k,)| k == SessionKind::Placement.as_str()) {
                // The placement flow folds its own attempts (POST /v1/placement/{id}/answers).
                return Ok(Applied::Skipped("placement attempt"));
            }
        }
        let Some((result, _)) = repo::attempts::get_result(&mut **tx, attempt.id).await? else {
            return Ok(Applied::Skipped("no result"));
        };
        let Some(item) = repo::items::get(&mut **tx, attempt.item_id)
            .await?
            .as_ref()
            .and_then(item_from_row)
        else {
            return Ok(Applied::Skipped("item not usable"));
        };
        let mut state = self.learner_state_in(tx, e.user_id).await?;
        // Recency uses the attempt time, never wall time, so a replay is identical.
        let observed_at = attempt.created_at;
        let evidence =
            self.engine
                .extract_evidence(&item, &result, EvidenceSource::Practice, observed_at);
        if evidence.is_empty() {
            return Ok(Applied::Updated(Vec::new()));
        }
        let changed = self.engine.apply_evidence(&mut state, &evidence);
        let mut per_skill: BTreeMap<String, i32> = BTreeMap::new();
        for ev in &evidence {
            let p = state
                .skills
                .get(&ev.skill_id)
                .map(|s| s.p_mastery)
                .unwrap_or(0.0);
            repo::learner::insert_evidence(&mut **tx, e.user_id, ev, p).await?;
            *per_skill.entry(ev.skill_id.to_string()).or_default() += 1;
        }
        for s in &changed {
            repo::learner::upsert_state(&mut **tx, s).await?;
            let n = per_skill.get(&s.skill_id.to_string()).copied().unwrap_or(1);
            repo::learner::upsert_daily(
                &mut **tx,
                e.user_id,
                &s.skill_id.to_string(),
                observed_at,
                s.p_mastery,
                n,
            )
            .await?;
        }
        Ok(Applied::Updated(changed))
    }

    /// Copy an event into `analytics_events` when the user consented to analytics.
    pub async fn sink_analytics(&self, event: &Event) -> CoreResult<bool> {
        let payload = serde_json::to_value(event).map_err(crate::CoreError::internal)?;
        Ok(repo::outbox::insert_analytics(
            &self.pool,
            &event.dedupe_key(),
            event.subject(),
            event.user_id(),
            &payload,
        )
        .await?)
    }
}

fn retryable(e: impl std::fmt::Display) -> HandleError {
    HandleError {
        message: e.to_string(),
        retryable: true,
    }
}

fn upgrade(core: &Weak<Core>) -> Result<Arc<Core>, HandleError> {
    core.upgrade().ok_or_else(|| retryable("core shut down"))
}

/// `engine-learner`: `attempt.scored` -> learner model -> `mastery.updated`.
pub struct LearnerConsumer {
    core: Weak<Core>,
}

impl LearnerConsumer {
    /// A consumer over this core.
    pub fn new(core: &Arc<Core>) -> Arc<Self> {
        Arc::new(Self {
            core: Arc::downgrade(core),
        })
    }
}

#[async_trait::async_trait]
impl EventHandler for LearnerConsumer {
    fn consumer(&self) -> &'static str {
        jetstream::CONSUMER_ENGINE
    }
    fn subjects(&self) -> &'static [&'static str] {
        &[subjects::ATTEMPT_SCORED]
    }
    async fn handle(&self, event: &Event) -> Result<(), HandleError> {
        let Event::AttemptScored(e) = event else {
            return Ok(());
        };
        let core = upgrade(&self.core)?;
        match core.apply_attempt_scored(e).await {
            Ok(a) => {
                tracing::debug!(attempt_id = %e.attempt_id, applied = ?a, "attempt.scored applied");
                Ok(())
            }
            Err(err) => Err(retryable(err)),
        }
    }
}

/// `analytics-sink`: every subject -> `analytics_events` (consented users only).
pub struct AnalyticsSink {
    core: Weak<Core>,
}

impl AnalyticsSink {
    /// A sink over this core.
    pub fn new(core: &Arc<Core>) -> Arc<Self> {
        Arc::new(Self {
            core: Arc::downgrade(core),
        })
    }
}

#[async_trait::async_trait]
impl EventHandler for AnalyticsSink {
    fn consumer(&self) -> &'static str {
        jetstream::CONSUMER_ANALYTICS
    }
    fn subjects(&self) -> &'static [&'static str] {
        &subjects::ALL
    }
    async fn handle(&self, event: &Event) -> Result<(), HandleError> {
        let core = upgrade(&self.core)?;
        core.sink_analytics(event)
            .await
            .map(|_| ())
            .map_err(retryable)
    }
}
