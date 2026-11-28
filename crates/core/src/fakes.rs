//! In-process implementations of the [`crate::ports`] traits.
//!
//! Used by tests, and by the gateway in local dev until the real crates land
//! (`clearspeak-audio`, `clearspeak-blobstore`, `clearspeak-engine`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use clearspeak_domain::{
    AudioQuality, FeedbackTip, PhoneError, PhoneScore, Phoneme, ScoringResult, SkillId,
    TipSeverity, WordScore,
};
use time::OffsetDateTime;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::error::ErrorCode;
use crate::ports::{
    AttemptNotifier, AttemptUpdate, AudioNormaliser, AudioRejection, BlobError, BlobStore,
    FeedbackComposer, NormalisedAudio, PresignedPut, ScoreInput, Scorer, ScoringFailure,
};

/// Accepts any non-empty upload as already-normalised PCM16. Uploads starting
/// with `SILENT` are rejected as `audio_silent` (to exercise the failure path).
#[derive(Debug, Default, Clone, Copy)]
pub struct PassthroughAudio;

impl AudioNormaliser for PassthroughAudio {
    fn normalise(
        &self,
        bytes: &[u8],
        _content_type: &str,
    ) -> Result<NormalisedAudio, AudioRejection> {
        if bytes.is_empty() {
            return Err(AudioRejection {
                code: ErrorCode::AudioUndecodable,
                detail: "Empty upload.".into(),
            });
        }
        if bytes.starts_with(b"SILENT") {
            return Err(AudioRejection {
                code: ErrorCode::AudioSilent,
                detail: ErrorCode::AudioSilent.learner_detail().into(),
            });
        }
        let duration_ms = u32::try_from(bytes.len() / 32).unwrap_or(u32::MAX).max(1);
        Ok(NormalisedAudio {
            duration_ms,
            wav: bytes.to_vec(),
            pcm16: bytes.to_vec(),
        })
    }
}

#[derive(Debug, Clone)]
struct PendingPut {
    key: String,
    content_type: String,
    max_bytes: u64,
    expires_at: OffsetDateTime,
}

/// An in-memory blob store. Presigned PUT URLs point at
/// `{public_base}/_dev/blobs/{token}`, which the gateway serves in dev mode
/// via [`MemoryBlobStore::accept_presigned_put`].
#[derive(Debug, Default)]
pub struct MemoryBlobStore {
    public_base: String,
    objects: Mutex<HashMap<String, (Bytes, String)>>,
    pending: Mutex<HashMap<String, PendingPut>>,
    deletes: AtomicU64,
}

impl MemoryBlobStore {
    /// A store whose presigned URLs start with `public_base` (for example `http://127.0.0.1:8080`).
    pub fn new(public_base: impl Into<String>) -> Self {
        MemoryBlobStore {
            public_base: public_base.into().trim_end_matches('/').to_owned(),
            ..Default::default()
        }
    }

    /// Complete a presigned PUT. `Err` carries an HTTP status for the dev route.
    pub fn accept_presigned_put(
        &self,
        token: &str,
        content_type: &str,
        bytes: Bytes,
    ) -> Result<(), u16> {
        let p = self
            .pending
            .lock()
            .map_err(|_| 500u16)?
            .get(token)
            .cloned()
            .ok_or(403u16)?;
        if p.expires_at < OffsetDateTime::now_utc() {
            return Err(403);
        }
        if !content_type.eq_ignore_ascii_case(&p.content_type) {
            return Err(403);
        }
        if bytes.len() as u64 > p.max_bytes {
            return Err(413);
        }
        self.objects
            .lock()
            .map_err(|_| 500u16)?
            .insert(p.key, (bytes, p.content_type));
        Ok(())
    }

    /// Whether an object exists.
    pub fn contains(&self, key: &str) -> bool {
        self.objects
            .lock()
            .map(|o| o.contains_key(key))
            .unwrap_or(false)
    }

    /// Number of stored objects.
    pub fn len(&self) -> usize {
        self.objects.lock().map(|o| o.len()).unwrap_or(0)
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of delete calls.
    pub fn delete_calls(&self) -> u64 {
        self.deletes.load(Ordering::Relaxed)
    }
}

fn poisoned<T>(_: T) -> BlobError {
    BlobError("poisoned lock".into())
}

#[async_trait::async_trait]
impl BlobStore for MemoryBlobStore {
    async fn put(&self, key: &str, bytes: Bytes, content_type: &str) -> Result<(), BlobError> {
        self.objects
            .lock()
            .map_err(poisoned)?
            .insert(key.to_owned(), (bytes, content_type.to_owned()));
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Bytes>, BlobError> {
        Ok(self
            .objects
            .lock()
            .map_err(poisoned)?
            .get(key)
            .map(|(b, _)| b.clone()))
    }

    async fn head(&self, key: &str) -> Result<Option<u64>, BlobError> {
        Ok(self
            .objects
            .lock()
            .map_err(poisoned)?
            .get(key)
            .map(|(b, _)| b.len() as u64))
    }

    async fn presign_put(
        &self,
        key: &str,
        content_type: &str,
        max_bytes: u64,
        ttl: Duration,
    ) -> Result<PresignedPut, BlobError> {
        let token = crate::security::random_token().map_err(|e| BlobError(e.to_string()))?;
        let expires_at = OffsetDateTime::now_utc() + ttl;
        self.pending.lock().map_err(poisoned)?.insert(
            token.clone(),
            PendingPut {
                key: key.to_owned(),
                content_type: content_type.to_owned(),
                max_bytes,
                expires_at,
            },
        );
        let mut headers = BTreeMap::new();
        headers.insert("Content-Type".to_owned(), content_type.to_owned());
        Ok(PresignedPut {
            url: format!("{}/_dev/blobs/{token}", self.public_base),
            headers,
            expires_at,
        })
    }

    async fn presign_get(&self, key: &str, _ttl: Duration) -> Result<String, BlobError> {
        Ok(format!("{}/_dev/blobs/get/{key}", self.public_base))
    }

    async fn delete(&self, key: &str) -> Result<(), BlobError> {
        self.deletes.fetch_add(1, Ordering::Relaxed);
        self.objects.lock().map_err(poisoned)?.remove(key);
        Ok(())
    }
}

/// How [`FakeScorer`] behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeScorerMode {
    /// Return a plausible result.
    Ok,
    /// Fail as unavailable.
    Unavailable,
    /// Sleep past any deadline.
    Hang,
}

/// A scorer that returns one word per token of the item text, each with a
/// substituted first phone, after an optional delay.
#[derive(Debug)]
pub struct FakeScorer {
    mode: Mutex<FakeScorerMode>,
    delay: Duration,
    calls: AtomicU64,
}

impl FakeScorer {
    /// A scorer in `mode` that waits `delay` before answering.
    pub fn new(mode: FakeScorerMode, delay: Duration) -> Self {
        FakeScorer {
            mode: Mutex::new(mode),
            delay,
            calls: AtomicU64::new(0),
        }
    }

    /// Change behaviour.
    pub fn set_mode(&self, mode: FakeScorerMode) {
        if let Ok(mut m) = self.mode.lock() {
            *m = mode;
        }
    }

    /// Calls so far.
    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::Relaxed)
    }
}

/// A deterministic result for `attempt_id` and `text` (used by fake scorers).
pub fn sample_result(attempt_id: Uuid, text: &str) -> ScoringResult {
    let words = text
        .split_whitespace()
        .filter(|w| *w != "/")
        .enumerate()
        .map(|(i, w)| {
            let start = u32::try_from(i).unwrap_or(0) * 400;
            WordScore {
                text: w.to_owned(),
                start_ms: start,
                end_ms: start + 400,
                score_0_100: 62,
                stress: None,
                phones: vec![
                    PhoneScore {
                        expected: Phoneme::Th,
                        recognized: Some(Phoneme::S),
                        start_ms: start,
                        end_ms: start + 200,
                        gop: -3.25,
                        score_0_100: 18,
                        error: Some(PhoneError::Substitution),
                        confidence: 0.88,
                    },
                    PhoneScore {
                        expected: Phoneme::Ih,
                        recognized: Some(Phoneme::Ih),
                        start_ms: start + 200,
                        end_ms: start + 400,
                        gop: -0.5,
                        score_0_100: 91,
                        error: None,
                        confidence: 0.75,
                    },
                ],
            }
        })
        .collect();
    ScoringResult {
        attempt_id,
        model_version: "fake-scorer-0".into(),
        audio_quality: AudioQuality {
            snr_db: 24.5,
            clipped: false,
            too_short: false,
        },
        words,
        prosody: None,
        overall_0_100: 62,
    }
}

#[async_trait::async_trait]
impl Scorer for FakeScorer {
    async fn score(&self, input: ScoreInput) -> Result<ScoringResult, ScoringFailure> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let mode = self.mode.lock().map(|m| *m).unwrap_or(FakeScorerMode::Ok);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        match mode {
            FakeScorerMode::Ok => Ok(sample_result(input.attempt_id, &input.target_text)),
            FakeScorerMode::Unavailable => Err(ScoringFailure::Unavailable("fake".into())),
            FakeScorerMode::Hang => {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Err(ScoringFailure::Timeout)
            }
        }
    }

    async fn score_detailed(
        &self,
        input: ScoreInput,
    ) -> Result<(ScoringResult, Option<clearspeak_domain::ProsodyDetail>), ScoringFailure> {
        let id = input.attempt_id;
        let r = self.score(input).await?;
        Ok((r, Some(sample_prosody(id))))
    }
}

/// A minimal rule-based composer: one tip per confident error, at most three.
/// Stand-in for `clearspeak_engine::FeedbackComposer` until P1-ENG-1 lands.
#[derive(Debug, Default, Clone, Copy)]
pub struct RuleFeedback;

impl FeedbackComposer for RuleFeedback {
    fn compose(
        &self,
        result: &ScoringResult,
        _l1: Option<&str>,
        _ui_lang: &str,
    ) -> Vec<FeedbackTip> {
        let mut tips = Vec::new();
        for (wi, w) in result.words.iter().enumerate() {
            for (pi, p) in w.phones.iter().enumerate() {
                let Some(err) = p.error else { continue };
                if p.confidence < 0.5 || tips.len() >= 3 {
                    continue;
                }
                let Ok(skill_id) = format!("phone:{}", p.expected).parse::<SkillId>() else {
                    continue;
                };
                let (severity, message) = match (err, p.recognized) {
                    (PhoneError::Substitution, Some(r)) => (
                        TipSeverity::Major,
                        format!(
                            "In \"{}\", aim for /{}/; it sounded like /{}/.",
                            w.text, p.expected, r
                        ),
                    ),
                    (PhoneError::Deletion, _) => (
                        TipSeverity::Major,
                        format!("In \"{}\", the /{}/ sound was missing.", w.text, p.expected),
                    ),
                    _ => (
                        TipSeverity::Minor,
                        format!("In \"{}\", work on the /{}/ sound.", w.text, p.expected),
                    ),
                };
                tips.push(FeedbackTip {
                    skill_id,
                    word_index: u32::try_from(wi).ok(),
                    phone_index: u32::try_from(pi).ok(),
                    severity,
                    message,
                });
            }
        }
        tips
    }
}

/// Records every update and re-broadcasts it (tests await on [`Self::subscribe`]).
#[derive(Debug)]
pub struct RecordingNotifier {
    tx: broadcast::Sender<(Uuid, AttemptUpdate)>,
    log: Mutex<Vec<(Uuid, AttemptUpdate)>>,
}

impl Default for RecordingNotifier {
    fn default() -> Self {
        RecordingNotifier {
            tx: broadcast::channel(1024).0,
            log: Mutex::new(Vec::new()),
        }
    }
}

impl RecordingNotifier {
    /// Subscribe to future updates.
    pub fn subscribe(&self) -> broadcast::Receiver<(Uuid, AttemptUpdate)> {
        self.tx.subscribe()
    }

    /// Everything so far.
    pub fn updates(&self) -> Vec<(Uuid, AttemptUpdate)> {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

impl AttemptNotifier for RecordingNotifier {
    fn notify(&self, user_id: Uuid, update: AttemptUpdate) {
        if let Ok(mut l) = self.log.lock() {
            l.push((user_id, update.clone()));
        }
        let _ = self.tx.send((user_id, update));
    }
}

/// A small prosody detail for an attempt (what a prosody-capable scorer returns).
pub fn sample_prosody(attempt_id: Uuid) -> clearspeak_domain::ProsodyDetail {
    clearspeak_domain::ProsodyDetail {
        attempt_id,
        model_version: "fake-prosody-0".into(),
        frame_ms: 10,
        learner_f0_hz: vec![None, Some(180.0), Some(185.5), Some(178.0), None],
        reference_f0_hz: None,
        syllables: vec![clearspeak_domain::SyllableProsody {
            word_index: 0,
            syllable_index: 0,
            start_ms: 0,
            end_ms: 400,
            expected_stress: clearspeak_domain::Stress::Primary,
            prominence: 1.0,
            detected_primary: true,
        }],
        nuclear_stress: None,
    }
}

/// A deterministic engine for tests, independent of the real engine's maths.
///
/// Skills `phone:TH`, `contrast:TH-S`, `phone:IH`. Evidence: one per item skill
/// with `success = overall / 100`. Model: Beta(1, 1) counts, due one day after
/// practice. Sessions serve unserved bank items in order (target 3 items);
/// placements probe unserved items in order (2 to 3 answers).
#[derive(Debug, Clone)]
pub struct FakeEngine {
    skills: clearspeak_engine::skills::SkillTable,
    config: clearspeak_engine::EngineConfig,
}

impl Default for FakeEngine {
    fn default() -> Self {
        use clearspeak_engine::skills::{SkillInfo, SkillTable};
        let skill = |id: &str, name: &str| SkillInfo {
            id: id.parse().expect("skill id"),
            display_name: name.to_owned(),
            functional_load: 3,
            prerequisites: Vec::new(),
            l1_priors: BTreeMap::new(),
        };
        let mut config = clearspeak_engine::EngineConfig::default();
        config.selector.target_items = 3;
        config.placement.min_items = 2;
        config.placement.max_items = 3;
        Self {
            skills: SkillTable::new(vec![
                skill("phone:TH", "The TH sound"),
                skill("contrast:TH-S", "TH versus S"),
                skill("phone:IH", "The IH vowel"),
            ]),
            config,
        }
    }
}

impl FakeEngine {
    fn choice(
        item: &clearspeak_domain::Item,
        reason: clearspeak_domain::ChoiceReason,
    ) -> Option<clearspeak_domain::ItemChoice> {
        let skill_id = item
            .primary_skill
            .clone()
            .or_else(|| item.skills.first().cloned())?;
        Some(clearspeak_domain::ItemChoice {
            item_id: item.id,
            content_id: item.content_id.clone(),
            skill_id,
            reason,
            why: "Practice this one next.".into(),
            expected_success: 0.75,
            gain: 0.1,
        })
    }

    fn fold(
        state: &mut clearspeak_domain::LearnerState,
        ev: &clearspeak_domain::SkillEvidence,
    ) -> clearspeak_domain::MasteryState {
        let prev = state.skills.get(&ev.skill_id).cloned().unwrap_or_else(|| {
            clearspeak_domain::MasteryState {
                user_id: state.user_id,
                skill_id: ev.skill_id.clone(),
                p_mastery: 0.5,
                uncertainty: 0.5,
                stability: 0.0,
                difficulty: 0.0,
                attempts: 0,
                last_practiced_at: None,
                due_at: None,
                alpha: 1.0,
                beta: 1.0,
                reps: 0,
                lapses: 0,
                trend: None,
            }
        });
        let mut s = prev;
        s.alpha += ev.success * ev.weight;
        s.beta += (1.0 - ev.success) * ev.weight;
        let n = s.alpha + s.beta;
        s.p_mastery = s.alpha / n;
        s.uncertainty = ((s.alpha * s.beta) / (n * n * (n + 1.0))).sqrt();
        s.attempts += 1;
        s.reps += 1;
        s.stability = 1.0;
        s.difficulty = 5.0;
        s.last_practiced_at = Some(ev.observed_at);
        s.due_at = Some(ev.observed_at + time::Duration::days(1));
        state.skills.insert(ev.skill_id.clone(), s.clone());
        s
    }
}

impl crate::engine::Engine for FakeEngine {
    fn skills(&self) -> &clearspeak_engine::skills::SkillTable {
        &self.skills
    }
    fn config(&self) -> &clearspeak_engine::EngineConfig {
        &self.config
    }

    fn extract_evidence(
        &self,
        item: &clearspeak_domain::Item,
        result: &ScoringResult,
        source: clearspeak_domain::EvidenceSource,
        observed_at: OffsetDateTime,
    ) -> Vec<clearspeak_domain::SkillEvidence> {
        item.skills
            .iter()
            .map(|s| clearspeak_domain::SkillEvidence {
                attempt_id: result.attempt_id,
                item_id: item.id,
                skill_id: s.clone(),
                success: f32::from(result.overall_0_100) / 100.0,
                weight: 1.0,
                source,
                observed_at,
            })
            .collect()
    }

    fn apply_evidence(
        &self,
        state: &mut clearspeak_domain::LearnerState,
        evidence: &[clearspeak_domain::SkillEvidence],
    ) -> Vec<clearspeak_domain::MasteryState> {
        let mut out: Vec<clearspeak_domain::MasteryState> = Vec::new();
        for ev in evidence {
            let s = Self::fold(state, ev);
            out.retain(|o| o.skill_id != s.skill_id);
            out.push(s);
        }
        out
    }

    fn plan_session(
        &self,
        state: &clearspeak_domain::LearnerState,
        kind: clearspeak_domain::SessionKind,
        session_id: Uuid,
        now: OffsetDateTime,
    ) -> clearspeak_domain::SessionPlan {
        clearspeak_domain::SessionPlan {
            session_id,
            user_id: state.user_id,
            kind,
            status: clearspeak_domain::SessionStatus::Active,
            time_budget_s: 600,
            target_items: self.config.selector.target_items,
            focus_skills: self.focus_skills(state, 3),
            review_skills: self.due_skills(state, now),
            steps: Vec::new(),
            started_at: now,
            ended_at: None,
        }
    }

    fn next_item(
        &self,
        _state: &clearspeak_domain::LearnerState,
        session: &clearspeak_domain::SessionPlan,
        bank: &clearspeak_engine::bank::ItemBank,
        _ui_lang: &str,
    ) -> Option<clearspeak_domain::ItemChoice> {
        if session.steps.len() >= usize::from(session.target_items) {
            return None;
        }
        bank.items()
            .iter()
            .filter(|i| session.steps.iter().all(|s| s.item_id != i.id))
            .find_map(|i| Self::choice(i, clearspeak_domain::ChoiceReason::Explore))
    }

    fn summarize(
        &self,
        session: &clearspeak_domain::SessionPlan,
        before: &clearspeak_domain::LearnerState,
        after: &clearspeak_domain::LearnerState,
        now: OffsetDateTime,
    ) -> clearspeak_domain::SessionSummary {
        let scored: Vec<u8> = session
            .steps
            .iter()
            .filter_map(|s| s.overall_0_100)
            .collect();
        let mut skills: Vec<clearspeak_domain::SkillId> = Vec::new();
        for s in session.steps.iter().filter(|s| s.attempt_id.is_some()) {
            if !skills.contains(&s.skill_id) {
                skills.push(s.skill_id.clone());
            }
        }
        let changes = after
            .skills
            .values()
            .filter_map(|m| {
                let p_before = before
                    .skills
                    .get(&m.skill_id)
                    .map(|b| b.p_mastery)
                    .unwrap_or(0.5);
                ((m.p_mastery - p_before).abs() > f32::EPSILON).then(|| {
                    clearspeak_domain::MasteryChange {
                        skill_id: m.skill_id.clone(),
                        p_before,
                        p_after: m.p_mastery,
                    }
                })
            })
            .collect();
        let end = session.ended_at.unwrap_or(now);
        clearspeak_domain::SessionSummary {
            session_id: session.session_id,
            kind: session.kind,
            items_completed: u32::try_from(scored.len()).unwrap_or(u32::MAX),
            duration_s: u32::try_from((end - session.started_at).whole_seconds().max(0))
                .unwrap_or(0),
            average_overall_0_100: (!scored.is_empty()).then(|| {
                u8::try_from(
                    scored.iter().map(|&x| u32::from(x)).sum::<u32>() / scored.len() as u32,
                )
                .unwrap_or(100)
            }),
            skills_practised: skills,
            mastery_changes: changes,
        }
    }

    fn placement_start(
        &self,
        learner: clearspeak_domain::LearnerState,
        placement_id: Uuid,
        now: OffsetDateTime,
    ) -> clearspeak_domain::PlacementState {
        clearspeak_domain::PlacementState {
            placement_id,
            learner,
            probe_skills: self.skills.iter().map(|s| s.id.clone()).collect(),
            served: Vec::new(),
            answers: Vec::new(),
            min_items: self.config.placement.min_items,
            max_items: self.config.placement.max_items,
            started_at: now,
        }
    }

    fn placement_next(
        &self,
        state: &mut clearspeak_domain::PlacementState,
        bank: &clearspeak_engine::bank::ItemBank,
        _ui_lang: &str,
    ) -> clearspeak_domain::PlacementNext {
        let done = |state: &clearspeak_domain::PlacementState, me: &Self| {
            clearspeak_domain::PlacementNext::Done {
                result: clearspeak_domain::PlacementResult {
                    focus_skills: me.focus_skills(&state.learner, 3),
                    level_estimate: None,
                    items_answered: u8::try_from(state.answers.len()).unwrap_or(u8::MAX),
                    converged: false,
                },
            }
        };
        if state.answers.len() >= usize::from(state.max_items) {
            return done(state, self);
        }
        let pending = state
            .served
            .iter()
            .copied()
            .find(|id| state.answers.iter().all(|a| a.item_id != *id));
        let item = match pending {
            Some(id) => bank.get(id),
            None => bank.items().iter().find(|i| !state.served.contains(&i.id)),
        };
        match item.and_then(|i| Self::choice(i, clearspeak_domain::ChoiceReason::Placement)) {
            Some(choice) => {
                if !state.served.contains(&choice.item_id) {
                    state.served.push(choice.item_id);
                }
                clearspeak_domain::PlacementNext::Item { choice }
            }
            None => done(state, self),
        }
    }

    fn placement_answer(
        &self,
        state: &mut clearspeak_domain::PlacementState,
        item: &clearspeak_domain::Item,
        result: &ScoringResult,
        now: OffsetDateTime,
    ) -> bool {
        if state
            .answers
            .iter()
            .any(|a| a.attempt_id == result.attempt_id)
        {
            return false;
        }
        state.answers.push(clearspeak_domain::PlacementAnswer {
            item_id: item.id,
            attempt_id: result.attempt_id,
            skills: item.skills.clone(),
            overall_0_100: result.overall_0_100,
            answered_at: now,
        });
        let ev = self.extract_evidence(
            item,
            result,
            clearspeak_domain::EvidenceSource::Placement,
            now,
        );
        for e in &ev {
            Self::fold(&mut state.learner, e);
        }
        true
    }

    fn focus_skills(
        &self,
        state: &clearspeak_domain::LearnerState,
        n: usize,
    ) -> Vec<clearspeak_domain::SkillId> {
        let mut v: Vec<(f32, clearspeak_domain::SkillId)> = self
            .skills
            .iter()
            .map(|s| {
                (
                    state.skills.get(&s.id).map(|m| m.p_mastery).unwrap_or(0.5),
                    s.id.clone(),
                )
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        v.into_iter().take(n).map(|x| x.1).collect()
    }

    fn trend(
        &self,
        _history: &[(OffsetDateTime, f32)],
        _now: OffsetDateTime,
    ) -> Option<clearspeak_domain::Trend> {
        None
    }

    fn due_skills(
        &self,
        state: &clearspeak_domain::LearnerState,
        now: OffsetDateTime,
    ) -> Vec<clearspeak_domain::SkillId> {
        state
            .skills
            .values()
            .filter(|m| m.due_at.is_some_and(|d| d <= now))
            .map(|m| m.skill_id.clone())
            .collect()
    }
}
