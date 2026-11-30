//! The adaptive engine behind a port (P2-BE-1), plus the learner-state and
//! item-bank loading that feeds it.
//!
//! [`Engine`] mirrors the pure functions of `clearspeak_engine` (frozen Phase 2
//! signatures). Every method has a default that calls the real engine, so
//! [`RealEngine`] only supplies the skill table and configuration, and tests can
//! override single methods with deterministic fakes ([`crate::fakes::FakeEngine`]).

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clearspeak_domain::{
    CefrLevel, EvidenceSource, Item, ItemChoice, ItemKind, LearnerState, MasteryState,
    PlacementNext, PlacementState, ScoringResult, SessionKind, SessionPlan, SessionSummary,
    SkillEvidence, SkillId, Trend,
};
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::SkillTable;
use clearspeak_engine::{EngineConfig, learner, placement, progress, scheduler, selector};
use clearspeak_store::repo;
use clearspeak_store::repo::items::ItemRow;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::CoreResult;

/// The engine calls core makes. Pure and deterministic given their inputs.
pub trait Engine: Send + Sync + 'static {
    /// Skills, priors and display names.
    fn skills(&self) -> &SkillTable;
    /// Tunables.
    fn config(&self) -> &EngineConfig;

    /// Evidence per skill from one scored attempt.
    fn extract_evidence(
        &self,
        item: &Item,
        result: &ScoringResult,
        source: EvidenceSource,
        observed_at: OffsetDateTime,
    ) -> Vec<SkillEvidence> {
        learner::extract_evidence(item, result, source, observed_at, &self.config().learner)
    }

    /// Fold evidence into the learner with exactly one FSRS review plus Beta
    /// update per (attempt, skill): `clearspeak_engine::learner::observe`, which
    /// dedupes on that key. Returns the final state of each touched skill, in
    /// first-seen order.
    fn apply_evidence(
        &self,
        state: &mut LearnerState,
        evidence: &[SkillEvidence],
    ) -> Vec<MasteryState> {
        let changed = learner::observe(state, evidence, self.skills(), self.config());
        let mut out: Vec<MasteryState> = Vec::with_capacity(changed.len());
        for s in changed {
            if !out.iter().any(|o| o.skill_id == s.skill_id) {
                let last = state.skills.get(&s.skill_id).cloned().unwrap_or(s);
                out.push(last);
            }
        }
        out
    }

    /// Plan a new session.
    fn plan_session(
        &self,
        state: &LearnerState,
        kind: SessionKind,
        session_id: Uuid,
        now: OffsetDateTime,
    ) -> SessionPlan {
        selector::plan_session(state, kind, session_id, now, self.skills(), self.config())
    }

    /// Pick the next item, or `None` when the session should end.
    fn next_item(
        &self,
        state: &LearnerState,
        session: &SessionPlan,
        bank: &ItemBank,
        ui_lang: &str,
    ) -> Option<ItemChoice> {
        selector::next_item(state, session, bank, self.skills(), self.config(), ui_lang)
    }

    /// End-of-session summary.
    fn summarize(
        &self,
        session: &SessionPlan,
        before: &LearnerState,
        after: &LearnerState,
        now: OffsetDateTime,
    ) -> SessionSummary {
        selector::summarize(session, before, after, now)
    }

    /// Start a placement.
    fn placement_start(
        &self,
        learner: LearnerState,
        placement_id: Uuid,
        now: OffsetDateTime,
    ) -> PlacementState {
        placement::placement_start(learner, placement_id, now, self.skills(), self.config())
    }

    /// Next placement probe or the result.
    fn placement_next(
        &self,
        state: &mut PlacementState,
        bank: &ItemBank,
        ui_lang: &str,
    ) -> PlacementNext {
        placement::placement_next(state, bank, self.skills(), self.config(), ui_lang)
    }

    /// Fold a scored placement attempt in (false for a repeat).
    fn placement_answer(
        &self,
        state: &mut PlacementState,
        item: &Item,
        result: &ScoringResult,
        now: OffsetDateTime,
    ) -> bool {
        placement::placement_answer(state, item, result, now, self.skills(), self.config())
    }

    /// The `n` skills to focus on, highest priority first.
    fn focus_skills(&self, state: &LearnerState, n: usize) -> Vec<SkillId> {
        progress::focus_skills(state, self.skills(), n)
    }

    /// [`Engine::focus_skills`] with the Phase 5A mastery gate: `native_items` maps a
    /// skill to the number of items with native-level evidence (`None` keeps the
    /// pre-5A rule).
    fn focus_skills_gated(
        &self,
        state: &LearnerState,
        n: usize,
        native_items: Option<&BTreeMap<SkillId, usize>>,
    ) -> Vec<SkillId> {
        match native_items {
            None => self.focus_skills(state, n),
            Some(_) => progress::focus_skills_gated(state, self.skills(), n, native_items),
        }
    }

    /// Seven-day trend from daily points.
    fn trend(&self, history: &[(OffsetDateTime, f32)], now: OffsetDateTime) -> Option<Trend> {
        progress::trend(history, now)
    }

    /// Skills due for review now.
    fn due_skills(&self, state: &LearnerState, now: OffsetDateTime) -> Vec<SkillId> {
        scheduler::due_skills(state, now, &self.config().scheduler)
    }

    /// Learner-facing name of a skill (English).
    fn display_name(&self, skill: &SkillId) -> String {
        self.skills()
            .get(skill)
            .map(|s| s.display_name.clone())
            .unwrap_or_else(|| skill.to_string())
    }
}

/// The production engine: `clearspeak_engine` with a loaded skill table.
#[derive(Debug, Clone)]
pub struct RealEngine {
    skills: SkillTable,
    config: EngineConfig,
}

impl RealEngine {
    /// An engine over a skill table.
    pub fn new(skills: SkillTable, config: EngineConfig) -> Self {
        Self { skills, config }
    }
}

impl Engine for RealEngine {
    fn skills(&self) -> &SkillTable {
        &self.skills
    }
    fn config(&self) -> &EngineConfig {
        &self.config
    }
}

/// A domain [`Item`] from a database row (`None` if a stored value does not parse).
pub fn item_from_row(r: &ItemRow) -> Option<Item> {
    let kind: ItemKind = serde_json::from_value(serde_json::Value::String(r.kind.clone())).ok()?;
    let level: CefrLevel =
        serde_json::from_value(serde_json::Value::String(r.level.clone())).ok()?;
    let skills = r
        .skills
        .iter()
        .map(|s| SkillId::from_str(s))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let primary_skill = match &r.primary_skill {
        Some(s) => Some(SkillId::from_str(s).ok()?),
        None => None,
    };
    Some(Item {
        id: r.id,
        content_id: r.content_id.clone(),
        kind,
        text: r.text.clone(),
        phones: r.phones.clone(),
        skills,
        primary_skill,
        level,
        l1_tags: r.l1_tags.clone(),
    })
}

/// How long the in-memory item bank is reused before reloading from Postgres.
pub(crate) const BANK_TTL: Duration = Duration::from_secs(60);

/// Cached item bank, plus the IDs of its items that have reference audio.
#[derive(Default)]
pub(crate) struct BankCache {
    inner: tokio::sync::RwLock<Option<(Instant, Arc<ItemBank>)>>,
    audio: tokio::sync::RwLock<Option<(Instant, Arc<std::collections::HashSet<Uuid>>)>>,
}

impl Core {
    /// The `n` skills to focus on, using the Phase 5A native-evidence mastery gate
    /// when the learner has any levelled phone results (pre-5A data: the old rule).
    pub async fn focus_skills_for(
        &self,
        user_id: Uuid,
        state: &LearnerState,
        n: usize,
    ) -> CoreResult<Vec<SkillId>> {
        let counts = repo::learner::native_item_counts(
            &self.pool,
            user_id,
            clearspeak_engine::MIN_CONFIDENCE,
        )
        .await?;
        let native: Option<BTreeMap<SkillId, usize>> = counts.map(|rows| {
            rows.into_iter()
                .filter_map(|(s, c)| {
                    Some((SkillId::from_str(&s).ok()?, usize::try_from(c).unwrap_or(0)))
                })
                .collect()
        });
        Ok(self.engine.focus_skills_gated(state, n, native.as_ref()))
    }

    /// The item bank (active items), cached for [`BANK_TTL`].
    pub async fn item_bank(&self) -> CoreResult<Arc<ItemBank>> {
        if let Some((at, bank)) = self.bank.inner.read().await.as_ref()
            && at.elapsed() < BANK_TTL
        {
            return Ok(bank.clone());
        }
        let mut w = self.bank.inner.write().await;
        if let Some((at, bank)) = w.as_ref()
            && at.elapsed() < BANK_TTL
        {
            return Ok(bank.clone());
        }
        let rows = repo::items::list_active(&self.pool).await?;
        // Free-speech prompts are not drills: the planner never sees them.
        let rows: Vec<_> = rows.into_iter().filter(|r| r.kind != "prompt").collect();
        let items: Vec<Item> = rows.iter().filter_map(item_from_row).collect();
        if items.len() < rows.len() {
            tracing::warn!(
                skipped = rows.len() - items.len(),
                "items with unparseable fields left out of the bank"
            );
        }
        let bank = Arc::new(ItemBank::new(items));
        *w = Some((Instant::now(), bank.clone()));
        Ok(bank)
    }

    /// Drop the cached item bank (after seeding in tests).
    pub async fn reload_item_bank(&self) {
        *self.bank.inner.write().await = None;
        *self.bank.audio.write().await = None;
    }

    /// IDs of active items with at least one reference recording, cached for [`BANK_TTL`].
    /// Course lessons only serve these (see `courses.rs`).
    pub async fn items_with_audio(&self) -> CoreResult<Arc<std::collections::HashSet<Uuid>>> {
        if let Some((at, ids)) = self.bank.audio.read().await.as_ref()
            && at.elapsed() < BANK_TTL
        {
            return Ok(ids.clone());
        }
        let mut w = self.bank.audio.write().await;
        if let Some((at, ids)) = w.as_ref()
            && at.elapsed() < BANK_TTL
        {
            return Ok(ids.clone());
        }
        let ids = Arc::new(
            repo::items::ids_with_audio(&self.pool)
                .await?
                .into_iter()
                .collect::<std::collections::HashSet<Uuid>>(),
        );
        *w = Some((Instant::now(), ids.clone()));
        Ok(ids)
    }

    /// The engine.
    pub fn engine(&self) -> &dyn Engine {
        self.engine.as_ref()
    }

    /// The learner's current model state (pool connection).
    pub async fn learner_state(&self, user_id: Uuid) -> CoreResult<LearnerState> {
        let mut conn = self.pool.acquire().await?;
        self.learner_state_in(&mut conn, user_id).await
    }

    /// The learner's current model state, read on `conn` (for example inside a transaction).
    pub async fn learner_state_in(
        &self,
        conn: &mut PgConnection,
        user_id: Uuid,
    ) -> CoreResult<LearnerState> {
        let (l1, level, placement_at) = repo::learner::profile(&mut *conn, user_id).await?;
        let states = repo::learner::states(&mut *conn, user_id).await?;
        let level: Option<CefrLevel> =
            level.and_then(|l| serde_json::from_value(serde_json::Value::String(l)).ok());
        let as_of = states
            .iter()
            .filter_map(|s| s.last_practiced_at)
            .max()
            .unwrap_or(OffsetDateTime::UNIX_EPOCH);
        let skills: BTreeMap<SkillId, MasteryState> = states
            .into_iter()
            .map(|s| (s.skill_id.clone(), s))
            .collect();
        Ok(LearnerState {
            user_id,
            l1,
            level,
            skills,
            placement_done: placement_at.is_some(),
            as_of,
        })
    }
}

/// Load the skill table from `CONTENT_DIR`, or an empty table (with a warning)
/// when the engine cannot load it yet.
pub fn load_skill_table(content_dir: &std::path::Path) -> SkillTable {
    match SkillTable::load(content_dir) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %e, "skill table unavailable, using an empty one");
            SkillTable::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_scheduling_step_per_skill_per_attempt() {
        let engine = RealEngine::new(SkillTable::default(), EngineConfig::default());
        let user = Uuid::nil();
        let at = OffsetDateTime::UNIX_EPOCH + time::Duration::days(20_000);
        let mut state = LearnerState::new(user, Some("ja".into()), None, at);
        let skill: SkillId = "phone:TH".parse().unwrap();
        let ev = |attempt: Uuid, success: f32| SkillEvidence {
            attempt_id: attempt,
            item_id: Uuid::nil(),
            skill_id: skill.clone(),
            success,
            weight: 1.0,
            source: EvidenceSource::Practice,
            observed_at: at,
        };
        let a1 = Uuid::from_u128(1);
        // Two observations of one skill in one attempt: one review.
        let out = engine.apply_evidence(&mut state, &[ev(a1, 0.9), ev(a1, 0.2)]);
        assert_eq!(out.len(), 1);
        assert_eq!(state.skills[&skill].reps, 1);
        assert!(state.skills[&skill].due_at.is_some());
        // A second attempt is a second review.
        engine.apply_evidence(&mut state, &[ev(Uuid::from_u128(2), 0.9)]);
        assert_eq!(state.skills[&skill].reps, 2);
        assert_eq!(state.skills[&skill].attempts, 2);
    }
}
