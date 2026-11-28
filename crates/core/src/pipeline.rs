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

use clearspeak_domain::{
    EvidenceSource, FreeSpeechResult, Item, ItemKind, MasteryState, ScoringResult, SessionKind,
};
use clearspeak_engine::skills::SkillTable;
use clearspeak_events::{
    AttemptScored, Event, EventHandler, FreeSpeechScored, HandleError, MasteryUpdated, jetstream,
    subjects,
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

    /// Fold one `free_speech.scored` into the learner model (idempotent on its dedupe
    /// key) through a synthetic `prompt` item built from the scored words, at the
    /// free-speech or conversation evidence weight.
    pub async fn apply_free_speech_scored(&self, e: &FreeSpeechScored) -> CoreResult<Applied> {
        let key = Event::FreeSpeechScored(e.clone()).dedupe_key();
        let mut tx = self.pool.begin().await?;
        if !repo::outbox::mark_processed(&mut *tx, jetstream::CONSUMER_ENGINE, &key).await? {
            tx.rollback().await?;
            return Ok(Applied::Duplicate);
        }
        repo::learner::lock_user(&mut *tx, e.user_id).await?;
        let Some(row) = repo::freespeech::get(&mut *tx, e.attempt_id).await? else {
            tx.commit().await?;
            return Ok(Applied::Skipped("no free-speech result"));
        };
        if row.user_id != e.user_id {
            tx.commit().await?;
            return Ok(Applied::Skipped("attempt not scored for this user"));
        }
        let Ok(result) = serde_json::from_value::<FreeSpeechResult>(row.result) else {
            tx.commit().await?;
            return Ok(Applied::Skipped("result not readable"));
        };
        let scoring = result.to_scoring_result();
        let item_skills: Vec<String> = match e.item_id {
            Some(id) => repo::items::get(&mut *tx, id)
                .await?
                .map(|i| i.skills)
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let item = synthetic_item(e.attempt_id, &scoring, &item_skills, self.engine.skills());
        let source = if e.conversation_id.is_some() {
            EvidenceSource::Conversation
        } else {
            EvidenceSource::FreeSpeech
        };
        let mut state = self.learner_state_in(&mut tx, e.user_id).await?;
        let evidence = self
            .engine
            .extract_evidence(&item, &scoring, source, row.created_at);
        let changed = self
            .persist_evidence(&mut tx, e.user_id, &mut state, &evidence, row.created_at)
            .await?;
        let now = OffsetDateTime::now_utc();
        for s in &changed {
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
        Ok(Applied::Updated(changed))
    }

    async fn persist_evidence(
        &self,
        tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
        user_id: uuid::Uuid,
        state: &mut clearspeak_domain::LearnerState,
        evidence: &[clearspeak_domain::SkillEvidence],
        observed_at: OffsetDateTime,
    ) -> CoreResult<Vec<MasteryState>> {
        if evidence.is_empty() {
            return Ok(Vec::new());
        }
        let changed = self.engine.apply_evidence(state, evidence);
        let mut per_skill: BTreeMap<String, i32> = BTreeMap::new();
        for ev in evidence {
            let p = state
                .skills
                .get(&ev.skill_id)
                .map(|s| s.p_mastery)
                .unwrap_or(0.0);
            repo::learner::insert_evidence(&mut **tx, user_id, ev, p).await?;
            *per_skill.entry(ev.skill_id.to_string()).or_default() += 1;
        }
        for s in &changed {
            repo::learner::upsert_state(&mut **tx, s).await?;
            let n = per_skill.get(&s.skill_id.to_string()).copied().unwrap_or(1);
            repo::learner::upsert_daily(
                &mut **tx,
                user_id,
                &s.skill_id.to_string(),
                observed_at,
                s.p_mastery,
                n,
            )
            .await?;
        }
        Ok(changed)
    }

    /// Copy an event into `analytics_events` when the user consented to analytics. A
    /// completed deletion (`dsar.completed`, `kind: delete`) purges the learner's rows.
    pub async fn sink_analytics(&self, event: &Event) -> CoreResult<bool> {
        if let Event::DsarCompleted(d) = event
            && d.kind == clearspeak_domain::DsarKind::Delete
        {
            sqlx::query("DELETE FROM analytics_events WHERE user_id = $1")
                .bind(d.user_id)
                .execute(&self.pool)
                .await?;
            return Ok(false);
        }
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

/// The synthetic `prompt` item a free-speech answer is folded through: the scored
/// words as text, and as skills the phones they contain (plus the prompt item's own
/// skills) that the skill table knows.
pub fn synthetic_item(
    attempt_id: uuid::Uuid,
    scoring: &ScoringResult,
    item_skills: &[String],
    table: &SkillTable,
) -> Item {
    use std::str::FromStr;
    let mut skills: Vec<clearspeak_domain::SkillId> = Vec::new();
    let candidates = scoring
        .words
        .iter()
        .flat_map(|w| w.phones.iter())
        .map(|p| format!("phone:{}", p.expected))
        .chain(item_skills.iter().cloned());
    for c in candidates {
        if let Ok(id) = clearspeak_domain::SkillId::from_str(&c)
            && table.get(&id).is_some()
            && !skills.contains(&id)
        {
            skills.push(id);
        }
    }
    Item {
        id: attempt_id,
        content_id: format!("free-speech-{}", attempt_id.simple()),
        kind: ItemKind::Prompt,
        text: scoring
            .words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        phones: String::new(),
        primary_skill: None,
        skills,
        level: clearspeak_domain::CefrLevel::B1,
        l1_tags: Vec::new(),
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
        &[
            subjects::ATTEMPT_SCORED,
            subjects::FREE_SPEECH_SCORED,
            subjects::DSAR_COMPLETED,
        ]
    }
    async fn handle(&self, event: &Event) -> Result<(), HandleError> {
        let core = upgrade(&self.core)?;
        let e = match event {
            Event::AttemptScored(e) => e,
            Event::FreeSpeechScored(f) => {
                return core
                    .apply_free_speech_scored(f)
                    .await
                    .map(|a| tracing::debug!(attempt_id = %f.attempt_id, applied = ?a, "free_speech.scored applied"))
                    .map_err(retryable);
            }
            // The deletion worker already removed the learner's model rows; nothing is
            // cached in this consumer.
            _ => return Ok(()),
        };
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
