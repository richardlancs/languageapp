//! Coach streaming (P2-ENG-5 wiring) and the per-attempt detail endpoints.
//!
//! After `attempt.result` is pushed, a background task builds a grounded
//! [`CoachRequest`] (scores, words, L1, level and UI language only), asks the
//! [`clearspeak_llm::Coach`] (cache, provider, guardrails, template fallback),
//! stores the final text and pushes `coach.delta` chunks (LLM or cached text
//! only) and one `coach.done`. Scores are never held back by the coach; a slot
//! semaphore bounds concurrent provider calls.

use std::sync::Arc;

use clearspeak_domain::{
    CefrLevel, CoachFinding, CoachMessage, CoachRequest, CoachSkillHistory, CoachSource,
    FeedbackTip, ProsodyDetail, ScoringResult, TipSeverity,
};
use clearspeak_store::repo;
use clearspeak_store::repo::attempts::AttemptRow;
use clearspeak_store::repo::items::ItemRow;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::ports::AttemptUpdate;

/// Findings the coach may talk about (the composer's error tips, at most 3).
pub fn findings(result: &ScoringResult, tips: &[FeedbackTip]) -> Vec<CoachFinding> {
    tips.iter()
        .filter(|t| t.severity != TipSeverity::Info)
        .filter_map(|t| {
            let wi = t.word_index?;
            let word = result.words.get(usize::try_from(wi).ok()?)?;
            let phone = t
                .phone_index
                .and_then(|pi| word.phones.get(usize::try_from(pi).ok()?));
            Some(CoachFinding {
                skill_id: t.skill_id.clone(),
                word_index: wi,
                word: word.text.clone(),
                phone_index: t.phone_index,
                expected: phone.map(|p| p.expected),
                recognized: phone.and_then(|p| p.recognized),
                error: phone.and_then(|p| p.error),
                severity: t.severity,
                template_tip: t.message.clone(),
            })
        })
        .take(3)
        .collect()
}

fn source_str(s: CoachSource) -> &'static str {
    match s {
        CoachSource::Llm => "llm",
        CoachSource::Cache => "cache",
        CoachSource::Template => "template",
    }
}

fn parse_source(s: &str) -> CoachSource {
    match s {
        "llm" => CoachSource::Llm,
        "cache" => CoachSource::Cache,
        _ => CoachSource::Template,
    }
}

impl Core {
    /// Start the coach for a freshly scored attempt (no-op when the coach is off).
    pub(crate) fn spawn_coach(
        self: &Arc<Self>,
        attempt: &AttemptRow,
        item: &ItemRow,
        l1: Option<&str>,
        result: ScoringResult,
        feedback: Vec<FeedbackTip>,
    ) {
        if self.coach.is_none() {
            return;
        }
        let core = Arc::clone(self);
        let user_id = attempt.user_id;
        let attempt_id = attempt.id;
        let item_text = item.text.clone();
        let l1 = l1.map(str::to_owned);
        tokio::spawn(async move {
            if let Err(e) = core
                .run_coach(user_id, attempt_id, item_text, l1, result, feedback)
                .await
            {
                tracing::warn!(%attempt_id, error = %e, "coach failed");
            }
        });
    }

    async fn run_coach(
        &self,
        user_id: Uuid,
        attempt_id: Uuid,
        item_text: String,
        l1: Option<String>,
        result: ScoringResult,
        feedback: Vec<FeedbackTip>,
    ) -> CoreResult<()> {
        let Some(coach) = self.coach.clone() else {
            return Ok(());
        };
        let _slot = self
            .coach_slots
            .acquire()
            .await
            .map_err(CoreError::internal)?;
        // The learner's saved UI language decides the language of the coach text (FIX-006); the
        // server-wide default only applies when there is no profile. When it differs from the
        // language the tips were composed in, compose them again so the template fallback and
        // the finding hints match.
        let ui_lang = repo::users::get_profile(&self.pool, user_id)
            .await?
            .map(|p| p.ui_locale)
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| self.cfg.ui_lang.clone());
        let feedback = if ui_lang == self.cfg.ui_lang {
            feedback
        } else {
            self.feedback.compose(&result, l1.as_deref(), &ui_lang)
        };
        let found = findings(&result, &feedback);
        let state = self.learner_state(user_id).await?;
        let mut history: Vec<CoachSkillHistory> = Vec::new();
        for f in &found {
            if history.iter().any(|h| h.skill_id == f.skill_id) {
                continue;
            }
            let m = state.skills.get(&f.skill_id);
            history.push(CoachSkillHistory {
                skill_id: f.skill_id.clone(),
                p_mastery: m.map(|m| m.p_mastery),
                attempts: m.map(|m| m.attempts).unwrap_or(0),
                trend: m.and_then(|m| m.trend),
            });
        }
        let level: Option<CefrLevel> = state.level;
        let request = CoachRequest {
            attempt_id,
            l1,
            level,
            ui_lang,
            item_text,
            words: result.words.iter().map(|w| w.text.clone()).collect(),
            overall_0_100: result.overall_0_100,
            findings: found,
            history,
            sounds: clearspeak_domain::coach_sounds(&result, clearspeak_engine::MIN_CONFIDENCE),
        };
        let llm_started = std::time::Instant::now();
        let mut msg = coach.coach(&request, &feedback).await;
        if let Some(p) = coach.provider() {
            clearspeak_telemetry::metrics::record_llm(
                p.name(),
                if msg.source == CoachSource::Template {
                    "fallback"
                } else {
                    "ok"
                },
                llm_started.elapsed(),
            );
        }
        msg.attempt_id = attempt_id;
        if msg.text.chars().count() > 4000 {
            msg.text = msg.text.chars().take(4000).collect();
        }
        let (provider, model) = match coach.provider() {
            Some(p) if msg.source != CoachSource::Template => {
                (Some(p.name().to_owned()), Some(p.model().to_owned()))
            }
            _ => (None, None),
        };
        repo::coach::insert_message(
            &self.pool,
            attempt_id,
            &msg.text,
            source_str(msg.source),
            provider.as_deref(),
            model.as_deref(),
        )
        .await?;
        if msg.source != CoachSource::Template {
            for d in clearspeak_llm::chunk_message(&msg, coach.config().stream_chunk_chars) {
                self.notifier.notify(user_id, AttemptUpdate::CoachDelta(d));
            }
        }
        self.notifier.notify(user_id, AttemptUpdate::CoachDone(msg));
        Ok(())
    }

    /// `GET /v1/attempts/{id}/coach`: `404` while writing, with the coach off, or not scored.
    pub async fn get_coach(&self, user_id: Uuid, attempt_id: Uuid) -> CoreResult<CoachMessage> {
        let row = repo::coach::message_owned(&self.pool, attempt_id, user_id)
            .await?
            .ok_or_else(|| CoreError::with_detail(ErrorCode::NotFound, "No coach text yet."))?;
        Ok(CoachMessage {
            attempt_id: row.attempt_id,
            text: row.text,
            source: parse_source(&row.source),
        })
    }

    /// `GET /v1/attempts/{id}/prosody`: `404` until scored or without prosody.
    pub async fn get_prosody(&self, user_id: Uuid, attempt_id: Uuid) -> CoreResult<ProsodyDetail> {
        let v = repo::coach::prosody_owned(&self.pool, attempt_id, user_id)
            .await?
            .ok_or_else(|| {
                CoreError::with_detail(ErrorCode::NotFound, "No prosody detail for this attempt.")
            })?;
        serde_json::from_value(v).map_err(CoreError::internal)
    }
}
