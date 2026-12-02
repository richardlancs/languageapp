//! Free-speech answers (P3-ML-1 wiring) and audio streaming (P3-BE-2).
//!
//! A free-speech attempt is an `attempts` row with `task` set. Two ways in:
//! - streamed: [`Core::start_stream`] creates (or adopts) the attempt, opens a
//!   `StreamFreeSpeech` session on the [`crate::ports::FreeSpeechService`] and returns
//!   a bounded channel the gateway forwards 16 kHz PCM into. Partials are relayed to
//!   the learner's sockets as `stream.partial`; the final result is validated,
//!   persisted and pushed as `free_speech.result`.
//! - uploaded: the Phase 1 presigned/multipart flow; `run_scoring` hands attempts with a
//!   task to [`Core::run_free_speech_upload`] (`ScoreFreeSpeech`).
//!
//! Persistence ([`Core::persist_free_speech`]) writes `attempt_free_speech`, the
//! scored-words-only `ScoringResult` (so the attempt views keep working), queues
//! `free_speech.scored` (the learner model folds it at the lower free-speech or
//! conversation weight) and moves the attempt to `scored`, in one transaction.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use clearspeak_domain::{
    AttemptStatus, FreeSpeechResult, FreeSpeechTask, MAX_FREE_SPEECH_MS, StreamCodec, UsageKind,
};
use clearspeak_events::{Event, FreeSpeechScored};
use clearspeak_store::repo;
use clearspeak_store::repo::attempts::{AttemptRow, TransitionData};
use clearspeak_store::repo::items::ItemRow;
use time::OffsetDateTime;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::Core;
use crate::attempts::{ScoringJob, phone_rows};
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::lifecycle::{self, status_str};
use crate::outbox;
use crate::ports::{
    AttemptUpdate, FreeSpeechConfig, NormalisedAudio, ScoringFailure, StreamChunk, StreamUpdate,
};
use crate::profile::RecordingGate;

/// Bytes of 16 kHz mono PCM16 per millisecond.
pub const PCM_BYTES_PER_MS: usize = 32;

/// Chunks buffered between the gateway and the free-speech service. A full channel
/// stops the gateway reading the socket, which stops `stream.ack`: backpressure.
pub const STREAM_CHANNEL_CHUNKS: usize = 16;

/// Wire string of a task.
pub fn task_str(t: FreeSpeechTask) -> &'static str {
    match t {
        FreeSpeechTask::PictureDescription => "picture_description",
        FreeSpeechTask::OpenQuestion => "open_question",
        FreeSpeechTask::InterviewAnswer => "interview_answer",
        FreeSpeechTask::ConversationTurn => "conversation_turn",
    }
}

/// Parse a task wire string.
pub fn parse_task(s: &str) -> Option<FreeSpeechTask> {
    serde_json::from_value(serde_json::Value::String(s.to_owned())).ok()
}

/// Structural checks on a result from the free-speech service.
pub fn validate_free_speech(r: &FreeSpeechResult, attempt_id: Uuid) -> Result<(), String> {
    if r.attempt_id != attempt_id {
        return Err("attempt_id mismatch".into());
    }
    if r.duration_ms > MAX_FREE_SPEECH_MS {
        return Err(format!("duration_ms {} over the limit", r.duration_ms));
    }
    if !(0.0..=1.0).contains(&r.scored_word_ratio) {
        return Err("scored_word_ratio outside 0..=1".into());
    }
    if r.overall_0_100.is_some_and(|o| o > 100) {
        return Err("overall_0_100 over 100".into());
    }
    let mut prev_start = 0;
    for w in &r.words {
        if w.end_ms < w.start_ms || w.start_ms < prev_start {
            return Err("words out of order".into());
        }
        if !(0.0..=1.0).contains(&w.asr_confidence) {
            return Err("asr_confidence outside 0..=1".into());
        }
        prev_start = w.start_ms;
    }
    let n = u32::try_from(r.words.len()).unwrap_or(u32::MAX);
    for g in &r.low_confidence_regions {
        if g.word_start >= g.word_end || g.word_end > n || g.end_ms < g.start_ms {
            return Err("low-confidence region out of range".into());
        }
        // A region never covers a scored word: the pipeline refuses, it does not guess.
        if r.words[g.word_start as usize..g.word_end as usize]
            .iter()
            .any(|w| w.score.is_some())
        {
            return Err("low-confidence region covers a scored word".into());
        }
    }
    if let Some(i) = &r.intelligibility
        && (i.score_0_100 > 100
            || i.ci_low_0_100 > i.score_0_100
            || i.ci_high_0_100 < i.score_0_100)
    {
        return Err("intelligibility out of range".into());
    }
    r.to_scoring_result().validate().map_err(|e| e.to_string())
}

fn pcm_to_wav(pcm: &[u8]) -> Vec<u8> {
    let data_len = u32::try_from(pcm.len()).unwrap_or(u32::MAX);
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&16_000u32.to_le_bytes());
    w.extend_from_slice(&32_000u32.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    w.extend_from_slice(pcm);
    w
}

fn failure_error(f: &ScoringFailure) -> CoreError {
    match f {
        ScoringFailure::AsrUnavailable(_) => CoreError::with_detail(
            ErrorCode::AsrUnavailable,
            "Speech recognition is unavailable right now. Please try again later.",
        ),
        other => CoreError::with_detail(other.code(), other.code().learner_detail()),
    }
}

/// `stream.start` payload (after the gateway checked its shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamStartRequest {
    /// Client stream ID.
    pub stream_id: Uuid,
    /// Task.
    pub task: FreeSpeechTask,
    /// Prompt item (tasks other than `conversation_turn`).
    pub item_id: Option<Uuid>,
    /// Conversation (`conversation_turn`).
    pub conversation_id: Option<Uuid>,
    /// Learner-turn attempt from `POST /v1/conversations/{id}/turns`; `None` = create one.
    pub attempt_id: Option<Uuid>,
    /// Codec of the binary frames.
    pub codec: StreamCodec,
}

/// An accepted stream.
#[derive(Debug)]
pub struct StreamHandle {
    /// The attempt the audio belongs to.
    pub attempt_id: Uuid,
    /// Hard stop (90 s, or less when today's free-speech allowance is lower).
    pub max_duration_ms: u32,
    /// Decoded 16 kHz PCM16 in; [`StreamChunk::End`] finishes, dropping cancels.
    pub audio: mpsc::Sender<StreamChunk>,
}

struct StreamCtx {
    stream_id: Uuid,
    attempt: AttemptRow,
    item: Option<ItemRow>,
    gate: RecordingGate,
    max_bytes: usize,
}

impl Core {
    /// Accept a `stream.start`: ownership, consent, age and entitlement checks, then the
    /// attempt and the free-speech session. Errors come back to the client as `error`
    /// with `in_reply_to`.
    pub async fn start_stream(
        self: &Arc<Self>,
        user_id: Uuid,
        req: StreamStartRequest,
    ) -> CoreResult<StreamHandle> {
        self.limits
            .attempts_user
            .allow(&user_id.to_string())
            .map_err(CoreError::rate_limited)?;
        let gate = self.recording_gate(user_id).await?;
        let (attempt, item, hint, max_ms) = match req.task {
            FreeSpeechTask::ConversationTurn => {
                let conv = req.conversation_id.ok_or_else(|| {
                    CoreError::field(
                        "/payload/conversation_id",
                        "required",
                        "conversation_id is required for conversation_turn.",
                    )
                })?;
                if req.item_id.is_some() {
                    return Err(CoreError::field(
                        "/payload/item_id",
                        "invalid_value",
                        "item_id must be null for conversation_turn.",
                    ));
                }
                let attempt_id = match req.attempt_id {
                    Some(a) => a,
                    None => {
                        self.create_turn(user_id, conv, None, None)
                            .await?
                            .attempt_id
                    }
                };
                let turn = repo::conversations::turn_by_attempt(&self.pool, attempt_id)
                    .await?
                    .filter(|t| t.conversation_id == conv)
                    .ok_or_else(|| CoreError::with_detail(ErrorCode::NotFound, "No such turn."))?;
                let row = repo::attempts::get_owned(&self.pool, attempt_id, user_id)
                    .await?
                    .ok_or_else(|| CoreError::with_detail(ErrorCode::NotFound, "No such turn."))?;
                if row.status != status_str(AttemptStatus::Created) {
                    return Err(CoreError::with_detail(
                        ErrorCode::InvalidState,
                        "This turn already has audio.",
                    ));
                }
                let hint = self.conversation_hint(user_id, conv).await?;
                let _ = turn;
                (row, None, hint, MAX_FREE_SPEECH_MS)
            }
            task => {
                if req.attempt_id.is_some() || req.conversation_id.is_some() {
                    return Err(CoreError::field(
                        "/payload/attempt_id",
                        "invalid_value",
                        "attempt_id and conversation_id are only for conversation_turn.",
                    ));
                }
                let item_id = req.item_id.ok_or_else(|| {
                    CoreError::field("/payload/item_id", "required", "item_id is required.")
                })?;
                let item = match repo::items::get(&self.pool, item_id).await? {
                    Some(i) if repo::items::is_active(&self.pool, item_id).await? => i,
                    _ => return Err(CoreError::with_detail(ErrorCode::NotFound, "No such item.")),
                };
                if item.kind != "prompt" {
                    return Err(CoreError::field(
                        "/payload/item_id",
                        "invalid_value",
                        "Streaming is for open prompts; record read items with POST /v1/attempts.",
                    ));
                }
                // Gate: one second now, the rest of the measured duration once scored.
                let remaining = self
                    .remaining_usage(user_id, UsageKind::FreeSpeechSeconds)
                    .await?;
                self.consume_usage(user_id, UsageKind::FreeSpeechSeconds, 1)
                    .await?;
                let max_ms = remaining
                    .map(|r| r.saturating_mul(1000).min(MAX_FREE_SPEECH_MS))
                    .unwrap_or(MAX_FREE_SPEECH_MS)
                    .max(1000);
                let attempt_id = Uuid::new_v4();
                let prefix = format!("audio/{user_id}/{attempt_id}/");
                let row = repo::attempts::insert(
                    &self.pool,
                    &repo::attempts::NewAttempt {
                        id: attempt_id,
                        user_id,
                        item_id,
                        session_id: None,
                        audio_key: &prefix,
                        audio_mime: "audio/wav",
                        audio_retain_until: self.retain_until(gate.keep_audio),
                        task: Some(task_str(task)),
                    },
                )
                .await?;
                let hint = Some(item.text.clone());
                (row, Some(item), hint, max_ms)
            }
        };
        let task = attempt
            .task
            .as_deref()
            .and_then(parse_task)
            .unwrap_or(req.task);
        let config = FreeSpeechConfig {
            attempt_id: attempt.id,
            task,
            l1: gate.l1.clone(),
            target_accent: gate.target_accent.clone(),
            hint,
            max_duration_ms: max_ms,
        };
        let session = match self.p3.free_speech.open(config).await {
            Ok(s) => s,
            Err(f) => {
                self.fail_attempt(&attempt, AttemptStatus::Created, f.code())
                    .await;
                return Err(failure_error(&f));
            }
        };
        let (tx, rx) = mpsc::channel(STREAM_CHANNEL_CHUNKS);
        let ctx = StreamCtx {
            stream_id: req.stream_id,
            attempt: attempt.clone(),
            item,
            gate,
            max_bytes: max_ms as usize * PCM_BYTES_PER_MS,
        };
        let (pcm_tx, pcm_rx) = oneshot::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let core = Arc::clone(self);
        let c2 = Arc::clone(&cancelled);
        let fwd_attempt = attempt.clone();
        let max_bytes = ctx.max_bytes;
        tokio::spawn(async move {
            core.forward_stream(rx, session.audio, fwd_attempt, max_bytes, pcm_tx, c2)
                .await
        });
        let core = Arc::clone(self);
        tokio::spawn(async move {
            core.relay_updates(ctx, session.updates, pcm_rx, cancelled)
                .await
        });
        Ok(StreamHandle {
            attempt_id: attempt.id,
            max_duration_ms: max_ms,
            audio: tx,
        })
    }

    async fn forward_stream(
        self: Arc<Self>,
        mut rx: mpsc::Receiver<StreamChunk>,
        to_service: mpsc::Sender<StreamChunk>,
        attempt: AttemptRow,
        max_bytes: usize,
        pcm_tx: oneshot::Sender<Vec<u8>>,
        cancelled: Arc<AtomicBool>,
    ) {
        let mut pcm: Vec<u8> = Vec::new();
        let mut ended = false;
        while let Some(chunk) = rx.recv().await {
            match chunk {
                StreamChunk::Pcm(mut b) => {
                    let room = max_bytes.saturating_sub(pcm.len());
                    b.truncate(room);
                    pcm.extend_from_slice(&b);
                    if !b.is_empty() && to_service.send(StreamChunk::Pcm(b)).await.is_err() {
                        break;
                    }
                    if pcm.len() >= max_bytes {
                        ended = true;
                        break;
                    }
                }
                StreamChunk::End => {
                    ended = true;
                    break;
                }
            }
        }
        if !ended {
            cancelled.store(true, Ordering::SeqCst);
            return; // dropping `to_service` without End cancels the session
        }
        let prefix = attempt.audio_key.clone().unwrap_or_default();
        let audio = NormalisedAudio {
            duration_ms: u32::try_from(pcm.len() / PCM_BYTES_PER_MS).unwrap_or(u32::MAX),
            wav: pcm_to_wav(&pcm),
            pcm16: Vec::new(),
        };
        match self
            .mark_uploaded(attempt.id, &prefix, &audio, AttemptStatus::Created)
            .await
        {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                cancelled.store(true, Ordering::SeqCst);
                return;
            }
        }
        if let Ok(crate::lifecycle::Transition::Applied(_)) = self
            .transition(
                attempt.id,
                AttemptStatus::Uploaded,
                AttemptStatus::Scoring,
                &TransitionData::default(),
            )
            .await
        {
            self.notifier.notify(
                attempt.user_id,
                AttemptUpdate::Status {
                    attempt_id: attempt.id,
                    status: AttemptStatus::Scoring,
                    failure: None,
                },
            );
        }
        let _ = pcm_tx.send(pcm);
        let _ = to_service.send(StreamChunk::End).await;
    }

    async fn relay_updates(
        self: Arc<Self>,
        ctx: StreamCtx,
        mut updates: mpsc::Receiver<Result<StreamUpdate, ScoringFailure>>,
        pcm_rx: oneshot::Receiver<Vec<u8>>,
        cancelled: Arc<AtomicBool>,
    ) {
        let user_id = ctx.attempt.user_id;
        let overall = Duration::from_millis(u64::from(MAX_FREE_SPEECH_MS))
            + self.cfg.stream_final_timeout * 2;
        let deadline = tokio::time::Instant::now() + overall;
        let mut pcm_rx = Some(pcm_rx);
        loop {
            let next = tokio::time::timeout_at(deadline, updates.recv()).await;
            match next {
                Ok(Some(Ok(StreamUpdate::Partial { result, .. }))) => {
                    if result.attempt_id == ctx.attempt.id {
                        self.notifier.notify(
                            user_id,
                            AttemptUpdate::StreamPartial {
                                stream_id: ctx.stream_id,
                                result,
                            },
                        );
                    }
                }
                Ok(Some(Ok(StreamUpdate::Final { mut result, .. }))) => {
                    let _pcm = match pcm_rx.take() {
                        Some(rx) => tokio::time::timeout(Duration::from_secs(5), rx)
                            .await
                            .ok()
                            .and_then(Result::ok),
                        None => None,
                    };
                    result.is_partial = false;
                    if let Err(e) = self
                        .persist_free_speech(
                            &ctx.attempt,
                            ctx.item.as_ref(),
                            &ctx.gate,
                            *result,
                            Some(ctx.stream_id),
                        )
                        .await
                    {
                        tracing::error!(attempt_id = %ctx.attempt.id, error = %e, "persisting free speech failed");
                        self.stream_failed(&ctx.attempt, ErrorCode::Internal).await;
                    }
                    return;
                }
                Ok(Some(Err(f))) => {
                    tracing::warn!(attempt_id = %ctx.attempt.id, failure = ?f, "free-speech stream failed");
                    self.stream_failed(&ctx.attempt, f.code()).await;
                    return;
                }
                Ok(None) => {
                    let code = if cancelled.load(Ordering::SeqCst) {
                        ErrorCode::InvalidState
                    } else {
                        ErrorCode::ScoringUnavailable
                    };
                    self.stream_failed(&ctx.attempt, code).await;
                    return;
                }
                Err(_) => {
                    self.stream_failed(&ctx.attempt, ErrorCode::ScoringTimeout)
                        .await;
                    return;
                }
            }
        }
    }

    async fn stream_failed(&self, attempt: &AttemptRow, code: ErrorCode) {
        for from in [
            AttemptStatus::Created,
            AttemptStatus::Uploaded,
            AttemptStatus::Scoring,
        ] {
            self.fail_attempt(attempt, from, code).await;
        }
        if code != ErrorCode::InvalidState {
            self.notifier.notify(
                attempt.user_id,
                AttemptUpdate::StreamError {
                    code,
                    detail: code.learner_detail().to_owned(),
                },
            );
        }
        self.delete_audio(attempt).await;
    }

    /// Give back what a free-speech attempt was charged when it was created, because it
    /// failed before it was scored (no speech, too short, undecodable, scoring error).
    /// Called only for the caller that won the `-> failed` transition (see
    /// `fail_attempt`), so it happens at most once per attempt. Streams and uploads of
    /// open prompts charge one `free_speech_seconds` up front (the rest of the duration is
    /// recorded only after scoring); a conversation turn charges one `conversation_turns`
    /// when it is created. A take that fails costs the learner nothing, as for drills.
    pub(crate) async fn refund_free_speech_attempt(&self, attempt: &AttemptRow) {
        let kind = match attempt.task.as_deref().and_then(parse_task) {
            Some(FreeSpeechTask::ConversationTurn) => UsageKind::ConversationTurns,
            Some(_) => UsageKind::FreeSpeechSeconds,
            None => return,
        };
        self.refund_usage(attempt.user_id, kind, 1).await;
    }

    /// Score an uploaded free-speech answer (`ScoreFreeSpeech`).
    pub(crate) async fn run_free_speech_upload(self: Arc<Self>, job: ScoringJob) {
        let id = job.attempt.id;
        match self
            .transition(
                id,
                AttemptStatus::Uploaded,
                AttemptStatus::Scoring,
                &TransitionData::default(),
            )
            .await
        {
            Ok(crate::lifecycle::Transition::Applied(_)) => {}
            _ => return,
        }
        self.notifier.notify(
            job.attempt.user_id,
            AttemptUpdate::Status {
                attempt_id: id,
                status: AttemptStatus::Scoring,
                failure: None,
            },
        );
        let task = job
            .attempt
            .task
            .as_deref()
            .and_then(parse_task)
            .unwrap_or(FreeSpeechTask::OpenQuestion);
        let is_turn = task == FreeSpeechTask::ConversationTurn;
        let hint = if is_turn {
            match repo::conversations::turn_by_attempt(&self.pool, id).await {
                Ok(Some(t)) => self
                    .conversation_hint(job.attempt.user_id, t.conversation_id)
                    .await
                    .ok()
                    .flatten(),
                _ => None,
            }
        } else {
            Some(job.item.text.clone())
        };
        let config = FreeSpeechConfig {
            attempt_id: id,
            task,
            l1: job.gate.l1.clone(),
            target_accent: job.gate.target_accent.clone(),
            hint,
            max_duration_ms: MAX_FREE_SPEECH_MS,
        };
        let started = Instant::now();
        let outcome = match tokio::time::timeout(
            self.cfg.free_speech_timeout,
            self.p3.free_speech.score(config, job.pcm16),
        )
        .await
        {
            Ok(r) => r,
            Err(_) => Err(ScoringFailure::Timeout),
        };
        let item = (!is_turn).then_some(&job.item);
        let ok = match outcome {
            Ok(result) => match self
                .persist_free_speech(&job.attempt, item, &job.gate, result, None)
                .await
            {
                Ok(done) => done,
                Err(e) => {
                    tracing::error!(attempt_id = %id, error = %e, "persisting free speech failed");
                    self.fail_attempt(&job.attempt, AttemptStatus::Scoring, ErrorCode::Internal)
                        .await;
                    false
                }
            },
            Err(f) => {
                self.fail_attempt(&job.attempt, AttemptStatus::Scoring, f.code())
                    .await;
                false
            }
        };
        tracing::info!(attempt_id = %id, ms = started.elapsed().as_millis(), ok, "free-speech upload scored");
        if !ok {
            self.delete_audio(&job.attempt).await;
        }
    }

    /// Validate and persist a final free-speech result (see the module docs), push it,
    /// record the usage and, for a conversation turn, start the partner's reply.
    pub(crate) async fn persist_free_speech(
        self: &Arc<Self>,
        attempt: &AttemptRow,
        item: Option<&ItemRow>,
        gate: &RecordingGate,
        result: FreeSpeechResult,
        stream_id: Option<Uuid>,
    ) -> CoreResult<bool> {
        validate_free_speech(&result, attempt.id).map_err(CoreError::internal)?;
        let task = result.task;
        let scoring = result.to_scoring_result();
        let feedback = self.feedback.compose(
            &scoring,
            gate.l1.as_deref(),
            gate.ui_lang(&self.cfg.ui_lang),
        );
        let item_skills = item.map(|i| i.skills.clone()).unwrap_or_default();
        let phones = phone_rows(&scoring, &item_skills);
        lifecycle::check(AttemptStatus::Scoring, AttemptStatus::Scored)?;
        let json = serde_json::to_value(&result).map_err(CoreError::internal)?;
        let intel = result.intelligibility.as_ref();
        let conversation_id = if task == FreeSpeechTask::ConversationTurn {
            repo::conversations::turn_by_attempt(&self.pool, attempt.id)
                .await?
                .map(|t| t.conversation_id)
        } else {
            None
        };
        let mut tx = self.pool.begin().await?;
        if !repo::attempts::insert_result(&mut tx, attempt.user_id, &scoring, &feedback, &phones)
            .await?
        {
            tx.rollback().await?;
            return Ok(false);
        }
        repo::freespeech::insert(
            &mut *tx,
            &repo::freespeech::NewFreeSpeech {
                attempt_id: attempt.id,
                user_id: attempt.user_id,
                task: task_str(task),
                result: &json,
                duration_ms: i32::try_from(result.duration_ms).unwrap_or(i32::MAX),
                intelligibility_0_100: intel.map(|i| i16::from(i.score_0_100)),
                reliable: intel.is_some_and(|i| i.reliable),
                model_version: &result.model_version,
            },
        )
        .await?;
        let data = TransitionData {
            model_version: Some(&result.model_version),
            ..Default::default()
        };
        let moved = repo::attempts::transition(
            &mut *tx,
            attempt.id,
            status_str(AttemptStatus::Scoring),
            status_str(AttemptStatus::Scored),
            &data,
        )
        .await?;
        if moved.is_none() {
            tx.rollback().await?;
            return Ok(false);
        }
        outbox::enqueue(
            &mut *tx,
            &Event::FreeSpeechScored(FreeSpeechScored {
                user_id: attempt.user_id,
                attempt_id: attempt.id,
                item_id: item.map(|i| i.id),
                conversation_id,
                task,
                duration_ms: result.duration_ms,
                scored_word_ratio: result.scored_word_ratio,
                overall_0_100: result.overall_0_100,
                intelligibility_0_100: intel.map(|i| i.score_0_100),
                ts: OffsetDateTime::now_utc(),
            }),
        )
        .await?;
        tx.commit().await?;

        clearspeak_telemetry::metrics::record_attempt("free_speech", "scored");
        self.notifier.notify(
            attempt.user_id,
            AttemptUpdate::Status {
                attempt_id: attempt.id,
                status: AttemptStatus::Scored,
                failure: None,
            },
        );
        if task != FreeSpeechTask::ConversationTurn {
            let secs = result.duration_ms.div_ceil(1000);
            self.record_usage(
                attempt.user_id,
                UsageKind::FreeSpeechSeconds,
                secs.saturating_sub(1),
            )
            .await;
        }
        self.notifier.notify(
            attempt.user_id,
            AttemptUpdate::FreeSpeechResult {
                attempt_id: attempt.id,
                stream_id,
                result: Box::new(result.clone()),
                feedback: feedback.clone(),
            },
        );
        match (conversation_id, item) {
            (Some(conv), _) => {
                let core = Arc::clone(self);
                let attempt_id = attempt.id;
                let user_id = attempt.user_id;
                tokio::spawn(async move {
                    core.on_learner_turn_scored(user_id, conv, attempt_id, result)
                        .await
                });
            }
            (None, Some(item)) => {
                self.spawn_coach(attempt, item, gate.l1.as_deref(), scoring, feedback);
            }
            (None, None) => {}
        }
        if !gate.keep_audio {
            self.delete_audio(attempt).await;
        }
        self.flush_outbox_logged().await;
        Ok(true)
    }

    /// `GET /v1/attempts/{id}/free-speech`: `404` until scored or for read attempts.
    pub async fn get_free_speech(
        &self,
        user_id: Uuid,
        attempt_id: Uuid,
    ) -> CoreResult<FreeSpeechResult> {
        let row = repo::freespeech::get(&self.pool, attempt_id)
            .await?
            .filter(|r| r.user_id == user_id)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound))?;
        serde_json::from_value(row.result).map_err(CoreError::internal)
    }

    /// `GET /v1/progress/intelligibility`.
    pub async fn intelligibility_trend(
        &self,
        user_id: Uuid,
        tz: Option<&str>,
        days: Option<&str>,
    ) -> CoreResult<serde_json::Value> {
        let tz = self.time_zone(tz).await?;
        let days = crate::progress::parse_days(days, 30)?;
        let rows = repo::freespeech::intelligibility_trend(&self.pool, user_id, &tz, days).await?;
        let (model_version, calibration) =
            repo::freespeech::latest_intelligibility_model(&self.pool, user_id)
                .await?
                .unwrap_or_else(|| {
                    let m = clearspeak_intelligibility::IntelligibilityModel::baseline();
                    let c = serde_json::to_value(m.calibration)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_else(|| "so762_proxy".into());
                    (m.version, c)
                });
        let points: Vec<serde_json::Value> = rows
            .into_iter()
            .map(|r| {
                serde_json::json!({
                    "day": r.day,
                    "score_0_100": r.score.clamp(0, 100),
                    "answers": r.answers,
                    "last_at": r.last_at.format(&time::format_description::well_known::Rfc3339).unwrap_or_default(),
                })
            })
            .collect();
        Ok(serde_json::json!({
            "calibration": calibration,
            "model_version": model_version,
            "points": points,
        }))
    }

    /// Bytes for a normalised WAV of streamed PCM (tests and tools).
    pub fn pcm_wav(pcm: &[u8]) -> Bytes {
        Bytes::from(pcm_to_wav(pcm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::sample_free_speech;

    fn cfg() -> FreeSpeechConfig {
        FreeSpeechConfig {
            attempt_id: Uuid::new_v4(),
            task: FreeSpeechTask::OpenQuestion,
            l1: Some("ja".into()),
            target_accent: "us".into(),
            hint: None,
            max_duration_ms: MAX_FREE_SPEECH_MS,
        }
    }

    #[test]
    fn sample_results_validate_and_bad_ones_do_not() {
        let c = cfg();
        let r = sample_free_speech(&c, 60_000, false);
        validate_free_speech(&r, c.attempt_id).unwrap();
        assert!(validate_free_speech(&r, Uuid::new_v4()).is_err());
        let mut bad = r.clone();
        bad.low_confidence_regions[0].word_start = 0;
        assert!(validate_free_speech(&bad, c.attempt_id).is_err());
        let mut bad = r;
        bad.duration_ms = MAX_FREE_SPEECH_MS + 1;
        assert!(validate_free_speech(&bad, c.attempt_id).is_err());
        for t in [
            FreeSpeechTask::PictureDescription,
            FreeSpeechTask::OpenQuestion,
            FreeSpeechTask::InterviewAnswer,
            FreeSpeechTask::ConversationTurn,
        ] {
            assert_eq!(parse_task(task_str(t)), Some(t));
        }
    }
}
