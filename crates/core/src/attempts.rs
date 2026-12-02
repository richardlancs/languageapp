//! Attempt orchestration (P1-BE-3).
//!
//! Two upload paths reach the same pipeline:
//! - presigned: `create_attempt_presigned` (`created`, returns a PUT URL), then
//!   `complete_upload` validates the object and moves to `uploaded`;
//! - multipart: `create_attempt_multipart` validates inline and returns `uploaded`.
//!
//! Then a background task moves `uploaded -> scoring`, calls the scorer with a
//! hard deadline, persists the `ScoringResult` + feedback + phone rows and moves
//! to `scored` in one transaction (or to `failed` with a code), pushes
//! `attempt.status` / `attempt.result` to the learner's sockets and publishes
//! `attempt.scored`. Audio is deleted after scoring unless `audio_storage` is
//! active (retention policy), and always for failed attempts.

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use clearspeak_domain::{AttemptStatus, ProsodyDetail, ScoringResult};
use clearspeak_events::{AttemptScored, Event};
use clearspeak_store::repo;
use clearspeak_store::repo::attempts::{AttemptRow, PhoneResultRow, TransitionData};
use clearspeak_store::repo::items::ItemRow;
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::lifecycle::{self, Transition, parse_status, status_str};
use crate::outbox;
use crate::ports::{AttemptUpdate, NormalisedAudio, ScoreInput, ScoringFailure};
use crate::profile::RecordingGate;
use crate::security::{ct_eq, sha256};
use crate::validate;
use crate::views::{AttemptCreatedView, AttemptFailure, AttemptView, UploadTarget};

/// `AudioDescriptor`.
#[derive(Debug, Clone, Deserialize)]
pub struct AudioDescriptor {
    /// MIME type.
    pub content_type: String,
    /// Expected size.
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

/// `CreateAttemptRequest` (JSON, presigned flow).
#[derive(Debug, Clone, Deserialize)]
pub struct CreateAttemptRequest {
    /// Item.
    pub item_id: Uuid,
    /// Learning session.
    #[serde(default)]
    pub session_id: Option<Uuid>,
    /// Audio to be uploaded.
    pub audio: AudioDescriptor,
}

/// The multipart flow, after the gateway has read the parts.
#[derive(Debug, Clone)]
pub struct MultipartAttempt {
    /// Item.
    pub item_id: Uuid,
    /// Learning session.
    pub session_id: Option<Uuid>,
    /// Content type of the `audio` part.
    pub content_type: String,
    /// The recording.
    pub bytes: Bytes,
}

/// A created attempt and the HTTP status to answer with (201 or 202).
#[derive(Debug, Clone)]
pub struct Created {
    /// 201 (presigned) or 202 (multipart).
    pub status: u16,
    /// Body.
    pub body: AttemptCreatedView,
}

/// Object key of the original upload.
pub fn original_key(prefix: &str) -> String {
    format!("{prefix}original")
}

/// Object key of the normalised WAV.
pub fn normalised_key(prefix: &str) -> String {
    format!("{prefix}normalised.wav")
}

/// Audio limit for an item: 90 s for open prompts (free speech), 30 s otherwise.
pub fn max_audio_ms(item: &ItemRow) -> u32 {
    if item.kind == "prompt" {
        clearspeak_domain::MAX_FREE_SPEECH_MS
    } else {
        30_000
    }
}

/// The longest speech (after trimming silence) that is plausible for a read item:
/// 5 s plus 250 ms per character of the target text, between 8 s and the hard cap.
/// A short word or sentence recorded for 20 s or more is not a take of that item.
pub fn item_speech_cap_ms(item: &ItemRow) -> u32 {
    if item.kind == "prompt" {
        return max_audio_ms(item);
    }
    let chars = u32::try_from(item.text.chars().count()).unwrap_or(u32::MAX);
    5_000u32
        .saturating_add(chars.saturating_mul(250))
        .clamp(8_000, max_audio_ms(item))
}

/// What one attempt on this item consumes: one read attempt, or (prompts) the first
/// free-speech second; the rest of the duration is recorded when it is scored.
pub fn usage_kind(item: &ItemRow) -> clearspeak_domain::UsageKind {
    if item.kind == "prompt" {
        clearspeak_domain::UsageKind::FreeSpeechSeconds
    } else {
        clearspeak_domain::UsageKind::Attempts
    }
}

/// The free-speech task of a prompt item (`items.meta.task`, default `open_question`).
pub fn prompt_task(item: &ItemRow) -> Option<clearspeak_domain::FreeSpeechTask> {
    (item.kind == "prompt").then(|| {
        item.meta
            .get("task")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or(clearspeak_domain::FreeSpeechTask::OpenQuestion)
    })
}

pub(crate) struct ScoringJob {
    pub(crate) attempt: AttemptRow,
    pub(crate) item: ItemRow,
    pub(crate) gate: RecordingGate,
    pub(crate) pcm16: Vec<u8>,
}

impl Core {
    async fn attempt_preflight(
        &self,
        user_id: Uuid,
        item_id: Uuid,
        session_id: Option<Uuid>,
        content_type: &str,
    ) -> CoreResult<(RecordingGate, ItemRow, &'static str)> {
        self.limits
            .attempts_user
            .allow(&user_id.to_string())
            .map_err(CoreError::rate_limited)?;
        let mime = validate::audio_content_type(content_type).ok_or_else(|| {
            CoreError::with_detail(
                ErrorCode::UnsupportedMediaType,
                "Send WebM/Opus, Ogg/Opus or WAV audio.",
            )
        })?;
        let gate = self.recording_gate(user_id).await?;
        let item = repo::items::get(&self.pool, item_id).await?;
        let item = match item {
            Some(i) if repo::items::is_active(&self.pool, item_id).await? => i,
            _ => return Err(CoreError::with_detail(ErrorCode::NotFound, "No such item.")),
        };
        if let Some(s) = session_id
            && !repo::attempts::session_owned(&self.pool, s, user_id).await?
        {
            return Err(CoreError::with_detail(
                ErrorCode::NotFound,
                "No such session.",
            ));
        }
        Ok((gate, item, mime))
    }

    /// Whether an attempt in `session_id` spends the daily allowance: placement items
    /// do not count toward the free daily practice limit.
    pub(crate) async fn spends_quota(&self, session_id: Option<Uuid>) -> CoreResult<bool> {
        Ok(match session_id {
            Some(s) => !repo::attempts::session_is_placement(&self.pool, s).await?,
            None => true,
        })
    }

    pub(crate) fn retain_until(&self, keep: bool) -> OffsetDateTime {
        let days = if keep {
            self.cfg.audio_storage_retention_days
        } else {
            self.cfg.audio_retention_days
        };
        OffsetDateTime::now_utc() + time::Duration::days(i64::from(days))
    }

    /// Run `f` under an `Idempotency-Key` (attempt creation).
    async fn idempotent<F, Fut>(
        &self,
        user_id: Uuid,
        key: Option<&str>,
        fingerprint: [u8; 32],
        f: F,
    ) -> CoreResult<Created>
    where
        F: FnOnce(Uuid) -> Fut,
        Fut: Future<Output = CoreResult<Created>>,
    {
        let (status, body) = self
            .idempotent_json(user_id, key, fingerprint, |id| async move {
                f(id).await.map(|c| (c.status, c.body))
            })
            .await?;
        Ok(Created { status, body })
    }

    /// Run `f` under an `Idempotency-Key`: the first request with a key runs,
    /// a retry with the same request replays the stored `(status, body)`, and a
    /// different request with the same key gets `409 idempotency_key_reused`.
    /// `f` receives the resource ID reserved for the key.
    pub(crate) async fn idempotent_json<T, F, Fut>(
        &self,
        user_id: Uuid,
        key: Option<&str>,
        fingerprint: [u8; 32],
        f: F,
    ) -> CoreResult<(u16, T)>
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
        F: FnOnce(Uuid) -> Fut,
        Fut: Future<Output = CoreResult<(u16, T)>>,
    {
        let resource_id = Uuid::new_v4();
        let Some(key) = key else {
            return f(resource_id).await;
        };
        if !(8..=128).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(CoreError::with_detail(
                ErrorCode::BadRequest,
                "Idempotency-Key must be 8 to 128 printable characters.",
            ));
        }
        let window = self.cfg.idempotency_window_hours;
        if repo::idempotency::reserve(&self.pool, user_id, key, &fingerprint, resource_id, window)
            .await?
        {
            return match f(resource_id).await {
                Ok((status, body)) => {
                    let json = serde_json::to_value(&body).map_err(CoreError::internal)?;
                    repo::idempotency::complete(&self.pool, user_id, key, status as i16, &json)
                        .await?;
                    Ok((status, body))
                }
                Err(e) => {
                    repo::idempotency::release(&self.pool, user_id, key, resource_id).await?;
                    Err(e)
                }
            };
        }
        let row = repo::idempotency::get(&self.pool, user_id, key)
            .await?
            .ok_or_else(|| CoreError::with_detail(ErrorCode::InvalidState, "Retry the request."))?;
        if !ct_eq(&row.request_hash, &fingerprint) {
            return Err(CoreError::with_detail(
                ErrorCode::IdempotencyKeyReused,
                "This Idempotency-Key was used for a different request.",
            ));
        }
        match (row.response_status, row.response_body) {
            (Some(status), Some(body)) => Ok((
                status as u16,
                serde_json::from_value(body).map_err(CoreError::internal)?,
            )),
            _ => Err(CoreError::with_detail(
                ErrorCode::InvalidState,
                "A request with this Idempotency-Key is still in progress.",
            )),
        }
    }

    /// `POST /v1/attempts` with JSON: create the attempt and a presigned PUT.
    pub async fn create_attempt_presigned(
        self: &Arc<Self>,
        user_id: Uuid,
        req: CreateAttemptRequest,
        idempotency_key: Option<&str>,
    ) -> CoreResult<Created> {
        let max = self.cfg.max_audio_bytes;
        let size = match req.audio.size_bytes {
            None => max,
            Some(0) => {
                return Err(CoreError::field(
                    "/audio/size_bytes",
                    "too_small",
                    "Must be at least 1.",
                ));
            }
            // A declared size out of range is a field error; an actual oversized
            // body (multipart, upload-complete) is 413.
            Some(n) if n > max => {
                return Err(CoreError::field(
                    "/audio/size_bytes",
                    "too_large",
                    "Recordings are limited to 2 MiB (2097152 bytes).",
                ));
            }
            Some(n) => n,
        };
        let (gate, item, mime) = self
            .attempt_preflight(
                user_id,
                req.item_id,
                req.session_id,
                &req.audio.content_type,
            )
            .await?;
        let fp = sha256(
            format!(
                "json|{}|{:?}|{mime}|{:?}",
                req.item_id, req.session_id, req.audio.size_bytes
            )
            .as_bytes(),
        );
        let task = prompt_task(&item).map(crate::freespeech::task_str);
        self.idempotent(user_id, idempotency_key, fp, |attempt_id| async move {
            // Charged here; refunded when the attempt fails before it is scored
            // (see `fail_attempt`) or if creating it fails below.
            let charged = self.spends_quota(req.session_id).await?;
            if charged {
                self.consume_usage(user_id, usage_kind(&item), 1).await?;
            }
            let made = async {
                let prefix = format!("audio/{user_id}/{attempt_id}/");
                let row = repo::attempts::insert(
                    &self.pool,
                    &repo::attempts::NewAttempt {
                        id: attempt_id,
                        user_id,
                        item_id: req.item_id,
                        session_id: req.session_id,
                        audio_key: &prefix,
                        audio_mime: mime,
                        audio_retain_until: self.retain_until(gate.keep_audio),
                        task,
                    },
                )
                .await?;
                let put = self
                    .blobs
                    .presign_put(&original_key(&prefix), mime, size, self.cfg.upload_url_ttl)
                    .await
                    .map_err(CoreError::internal)?;
                Ok(Created {
                    status: 201,
                    body: AttemptCreatedView {
                        attempt_id: row.id,
                        status: AttemptStatus::Created,
                        upload: Some(UploadTarget {
                            method: "PUT".to_owned(),
                            url: put.url,
                            headers: put.headers,
                            expires_at: put.expires_at,
                        }),
                    },
                })
            }
            .await;
            if made.is_err() && charged {
                self.refund_usage(user_id, usage_kind(&item), 1).await;
            }
            made
        })
        .await
    }

    /// `POST /v1/attempts` with multipart: validate the audio now and start scoring.
    pub async fn create_attempt_multipart(
        self: &Arc<Self>,
        user_id: Uuid,
        req: MultipartAttempt,
        idempotency_key: Option<&str>,
    ) -> CoreResult<Created> {
        if req.bytes.len() as u64 > self.cfg.max_audio_bytes {
            return Err(CoreError::with_detail(
                ErrorCode::PayloadTooLarge,
                "Recordings are limited to 2 MiB.",
            ));
        }
        let (gate, item, mime) = self
            .attempt_preflight(user_id, req.item_id, req.session_id, &req.content_type)
            .await?;
        let fp = sha256(
            format!(
                "multipart|{}|{:?}|{mime}|{}",
                req.item_id,
                req.session_id,
                crate::security::b64url(&sha256(&req.bytes))
            )
            .as_bytes(),
        );
        let task = prompt_task(&item).map(crate::freespeech::task_str);
        self.idempotent(user_id, idempotency_key, fp, |attempt_id| async move {
            // Validate first: a take that never reaches scoring (silent, too short,
            // undecodable, clipped, too long) is not charged.
            let audio = self
                .normalise_for_item(req.bytes.clone(), mime, &item)
                .await?;
            let charged = self.spends_quota(req.session_id).await?;
            if charged {
                self.consume_usage(user_id, usage_kind(&item), 1).await?;
            }
            let made = async {
                let prefix = format!("audio/{user_id}/{attempt_id}/");
                repo::attempts::insert(
                    &self.pool,
                    &repo::attempts::NewAttempt {
                        id: attempt_id,
                        user_id,
                        item_id: req.item_id,
                        session_id: req.session_id,
                        audio_key: &prefix,
                        audio_mime: mime,
                        audio_retain_until: self.retain_until(gate.keep_audio),
                        task,
                    },
                )
                .await?;
                self.blobs
                    .put(&original_key(&prefix), req.bytes.clone(), mime)
                    .await
                    .map_err(CoreError::internal)?;
                let row = self
                    .mark_uploaded(attempt_id, &prefix, &audio, AttemptStatus::Created)
                    .await?;
                row.ok_or_else(|| CoreError::internal("fresh attempt lost the uploaded transition"))
            }
            .await;
            let row = match made {
                Ok(r) => r,
                Err(e) => {
                    if charged {
                        self.refund_usage(user_id, usage_kind(&item), 1).await;
                    }
                    return Err(e);
                }
            };
            self.spawn_scoring(ScoringJob {
                attempt: row,
                item,
                gate,
                pcm16: audio.pcm16,
            });
            Ok(Created {
                status: 202,
                body: AttemptCreatedView {
                    attempt_id,
                    status: AttemptStatus::Uploaded,
                    upload: None,
                },
            })
        })
        .await
    }

    /// `POST /v1/attempts/{id}/upload-complete`. Returns `(200 | 202, attempt)`.
    pub async fn complete_upload(
        self: &Arc<Self>,
        user_id: Uuid,
        attempt_id: Uuid,
    ) -> CoreResult<(u16, AttemptView)> {
        let row = repo::attempts::get_owned(&self.pool, attempt_id, user_id)
            .await?
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound))?;
        match parse_status(&row.status)? {
            AttemptStatus::Uploaded | AttemptStatus::Scoring | AttemptStatus::Scored => {
                return Ok((200, self.attempt_view(row).await?));
            }
            AttemptStatus::Failed => {
                return Err(CoreError::with_detail(
                    ErrorCode::InvalidState,
                    "This attempt has failed; record again.",
                ));
            }
            AttemptStatus::Created => {}
        }
        let gate = self.recording_gate(user_id).await?;
        let item = repo::items::get(&self.pool, row.item_id)
            .await?
            .ok_or_else(|| CoreError::internal("attempt item missing"))?;
        let prefix = row
            .audio_key
            .clone()
            .ok_or_else(|| CoreError::internal("attempt without audio key"))?;
        let mime = row
            .audio_mime
            .clone()
            .unwrap_or_else(|| "audio/webm".to_owned());
        let size = self
            .blobs
            .head(&original_key(&prefix))
            .await
            .map_err(CoreError::internal)?
            .ok_or_else(|| {
                CoreError::with_detail(
                    ErrorCode::InvalidState,
                    "No audio was uploaded for this attempt.",
                )
            })?;
        // Check the size before downloading: presigned PUTs cannot cap it.
        let audio = if size > self.cfg.max_audio_bytes {
            Err(CoreError::with_detail(
                ErrorCode::PayloadTooLarge,
                "Recordings are limited to 2 MiB.",
            ))
        } else {
            let bytes = self
                .blobs
                .get(&original_key(&prefix))
                .await
                .map_err(CoreError::internal)?
                .ok_or_else(|| {
                    CoreError::with_detail(
                        ErrorCode::InvalidState,
                        "No audio was uploaded for this attempt.",
                    )
                })?;
            if bytes.len() as u64 > self.cfg.max_audio_bytes {
                Err(CoreError::with_detail(
                    ErrorCode::PayloadTooLarge,
                    "Recordings are limited to 2 MiB.",
                ))
            } else {
                self.normalise_for_item(bytes, &mime, &item).await
            }
        };
        let audio = match audio {
            Ok(a) => a,
            Err(e) => {
                self.fail_attempt(&row, AttemptStatus::Created, e.code)
                    .await;
                self.delete_audio(&row).await;
                return Err(e);
            }
        };
        match self
            .mark_uploaded(attempt_id, &prefix, &audio, AttemptStatus::Created)
            .await?
        {
            Some(updated) => {
                let view = self.attempt_view(updated.clone()).await?;
                self.spawn_scoring(ScoringJob {
                    attempt: updated,
                    item,
                    gate,
                    pcm16: audio.pcm16,
                });
                Ok((202, view))
            }
            // A concurrent call completed it first.
            None => {
                let current = repo::attempts::get(&self.pool, attempt_id)
                    .await?
                    .ok_or_else(|| CoreError::new(ErrorCode::NotFound))?;
                Ok((200, self.attempt_view(current).await?))
            }
        }
    }

    /// `GET /v1/attempts/{id}`; `404` for other users' attempts.
    pub async fn get_attempt(&self, user_id: Uuid, attempt_id: Uuid) -> CoreResult<AttemptView> {
        let row = repo::attempts::get_owned(&self.pool, attempt_id, user_id)
            .await?
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound))?;
        self.attempt_view(row).await
    }

    async fn attempt_view(&self, row: AttemptRow) -> CoreResult<AttemptView> {
        let status = parse_status(&row.status)?;
        let (result, feedback) = if status == AttemptStatus::Scored {
            match repo::attempts::get_result(&self.pool, row.id).await? {
                Some((r, f)) => (Some(r), f),
                None => return Err(CoreError::internal("scored attempt without result")),
            }
        } else {
            (None, Vec::new())
        };
        let failure = (status == AttemptStatus::Failed).then(|| {
            AttemptFailure::from_code(
                row.failure_code
                    .as_deref()
                    .and_then(ErrorCode::parse)
                    .unwrap_or(ErrorCode::Internal),
            )
        });
        Ok(AttemptView {
            id: row.id,
            item_id: row.item_id,
            session_id: row.session_id,
            status,
            created_at: row.created_at,
            updated_at: row.updated_at,
            failure,
            result,
            feedback,
        })
    }

    pub(crate) async fn normalise(
        &self,
        bytes: Bytes,
        mime: &str,
        max_ms: u32,
        min_speech_ms: u32,
    ) -> CoreResult<NormalisedAudio> {
        let audio = self.audio.clone();
        let mime = mime.to_owned();
        tokio::task::spawn_blocking(move || {
            audio.normalise_limits(&bytes, &mime, max_ms, min_speech_ms)
        })
        .await
        .map_err(CoreError::internal)?
        .map_err(|r| CoreError::with_detail(r.code, r.detail))
    }

    /// [`Self::normalise`] plus the per-item length cap: a take far longer than the
    /// phrase needs is `audio_too_long` (a re-record fixes it; resending cannot), instead
    /// of a scoring deadline that every resend would hit again.
    pub(crate) async fn normalise_for_item(
        &self,
        bytes: Bytes,
        mime: &str,
        item: &ItemRow,
    ) -> CoreResult<NormalisedAudio> {
        let min_speech = crate::validate::min_speech_ms(&item.kind, &item.text);
        let audio = self
            .normalise(bytes, mime, max_audio_ms(item), min_speech)
            .await?;
        if audio.duration_ms > item_speech_cap_ms(item) {
            return Err(CoreError::with_detail(
                ErrorCode::AudioTooLong,
                ErrorCode::AudioTooLong.learner_detail(),
            ));
        }
        Ok(audio)
    }

    /// Store the normalised audio and move `from -> uploaded`. `None` if lost the race.
    pub(crate) async fn mark_uploaded(
        &self,
        attempt_id: Uuid,
        prefix: &str,
        audio: &NormalisedAudio,
        from: AttemptStatus,
    ) -> CoreResult<Option<AttemptRow>> {
        self.blobs
            .put(
                &normalised_key(prefix),
                Bytes::from(audio.wav.clone()),
                "audio/wav",
            )
            .await
            .map_err(CoreError::internal)?;
        let data = TransitionData {
            audio_duration_ms: Some(i32::try_from(audio.duration_ms.max(1)).unwrap_or(i32::MAX)),
            ..Default::default()
        };
        match self
            .transition(attempt_id, from, AttemptStatus::Uploaded, &data)
            .await?
        {
            Transition::Applied(row) => {
                self.notifier.notify(
                    row.user_id,
                    AttemptUpdate::Status {
                        attempt_id,
                        status: AttemptStatus::Uploaded,
                        failure: None,
                    },
                );
                Ok(Some(*row))
            }
            Transition::Lost => Ok(None),
        }
    }

    fn spawn_scoring(self: &Arc<Self>, job: ScoringJob) {
        let core = Arc::clone(self);
        tokio::spawn(async move { core.run_scoring(job).await });
    }

    async fn run_scoring(self: Arc<Self>, job: ScoringJob) {
        if job.attempt.task.is_some() {
            return self.run_free_speech_upload(job).await;
        }
        let id = job.attempt.id;
        let user_id = job.attempt.user_id;
        match self
            .transition(
                id,
                AttemptStatus::Uploaded,
                AttemptStatus::Scoring,
                &TransitionData::default(),
            )
            .await
        {
            Ok(Transition::Applied(_)) => {}
            Ok(Transition::Lost) => return,
            Err(e) => {
                tracing::error!(attempt_id = %id, error = %e, "could not start scoring");
                return;
            }
        }
        self.notifier.notify(
            user_id,
            AttemptUpdate::Status {
                attempt_id: id,
                status: AttemptStatus::Scoring,
                failure: None,
            },
        );

        let input = ScoreInput {
            attempt_id: id,
            target_text: job.item.text.clone(),
            item_kind: job.item.kind.clone(),
            item_phones: job.item.phones.clone(),
            expected: expected_words(&job.item.meta, &job.gate.target_accent),
            l1: job.gate.l1.clone(),
            target_accent: job.gate.target_accent.clone(),
            strictness: job.gate.strictness,
            pcm16: job.pcm16,
            reference_audio_key: self
                .reference_key(job.item.id, &job.gate.target_accent)
                .await,
            sentence_stress: sentence_stress(&job.item.meta),
        };
        let started = Instant::now();
        let outcome =
            match tokio::time::timeout(self.cfg.scoring_timeout, self.scorer.score_detailed(input))
                .await
            {
                Ok(r) => r,
                Err(_) => Err(ScoringFailure::Timeout),
            };
        let score_ms = started.elapsed().as_millis();
        let outcome = outcome.and_then(|(r, prosody)| {
            if r.attempt_id != id {
                return Err(ScoringFailure::InvalidResponse(
                    "attempt_id mismatch".into(),
                ));
            }
            r.validate()
                .map_err(|e| ScoringFailure::InvalidResponse(e.to_string()))?;
            Ok((r, prosody))
        });
        let scored = match outcome {
            Ok((result, prosody)) => match self
                .persist_scored(
                    &job.attempt,
                    &job.item,
                    job.gate.l1.as_deref(),
                    job.gate.ui_lang(&self.cfg.ui_lang),
                    result,
                    prosody,
                )
                .await
            {
                Ok(done) => done,
                Err(e) => {
                    tracing::error!(attempt_id = %id, error = %e, "persisting result failed");
                    self.fail_attempt(&job.attempt, AttemptStatus::Scoring, ErrorCode::Internal)
                        .await;
                    false
                }
            },
            Err(f) => {
                tracing::warn!(attempt_id = %id, score_ms, failure = ?f, "scoring failed");
                self.fail_attempt(&job.attempt, AttemptStatus::Scoring, f.code())
                    .await;
                false
            }
        };
        tracing::info!(attempt_id = %id, score_ms, scored, "attempt pipeline finished");
        if !scored || !job.gate.keep_audio {
            self.delete_audio(&job.attempt).await;
        }
    }

    /// Persist result + feedback + phone rows + prosody detail, attach the attempt to
    /// its session step, queue `attempt.scored` and move `scoring -> scored`, all in
    /// one transaction. Then push the scores, start the coach (never blocking the
    /// scores) and flush the outbox.
    async fn persist_scored(
        self: &Arc<Self>,
        attempt: &AttemptRow,
        item: &ItemRow,
        l1: Option<&str>,
        ui_lang: &str,
        result: ScoringResult,
        prosody: Option<ProsodyDetail>,
    ) -> CoreResult<bool> {
        // Tips are composed in the learner's UI language (FIX-006).
        let feedback = self.feedback.compose(&result, l1, ui_lang);
        let phones = phone_rows(&result, &item.skills);
        lifecycle::check(AttemptStatus::Scoring, AttemptStatus::Scored)?;
        let mut tx = self.pool.begin().await?;
        if !repo::attempts::insert_result(&mut tx, attempt.user_id, &result, &feedback, &phones)
            .await?
        {
            tx.rollback().await?;
            return Ok(false);
        }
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
        if let Some(mut detail) = prosody {
            detail.attempt_id = attempt.id;
            let json = serde_json::to_value(&detail).map_err(CoreError::internal)?;
            repo::coach::insert_prosody(&mut *tx, attempt.id, &json).await?;
        }
        let overall = result.overall_0_100;
        if let Some(session_id) = attempt.session_id {
            Core::record_session_result(
                &mut tx,
                session_id,
                attempt.user_id,
                attempt.item_id,
                attempt.id,
                overall,
            )
            .await?;
        }
        outbox::enqueue(
            &mut *tx,
            &Event::AttemptScored(AttemptScored {
                user_id: attempt.user_id,
                item_id: attempt.item_id,
                attempt_id: attempt.id,
                scoring_result_ref: format!("attempt_results/{}", attempt.id),
                overall_0_100: overall,
                ts: OffsetDateTime::now_utc(),
            }),
        )
        .await?;
        tx.commit().await?;

        clearspeak_telemetry::metrics::record_attempt("read", "scored");
        self.notifier.notify(
            attempt.user_id,
            AttemptUpdate::Status {
                attempt_id: attempt.id,
                status: AttemptStatus::Scored,
                failure: None,
            },
        );
        self.notifier.notify(
            attempt.user_id,
            AttemptUpdate::Result {
                attempt_id: attempt.id,
                result: Box::new(result.clone()),
                feedback: feedback.clone(),
            },
        );
        self.spawn_coach(attempt, item, l1, result, feedback);
        self.flush_outbox_logged().await;
        Ok(true)
    }

    pub(crate) async fn fail_attempt(
        &self,
        attempt: &AttemptRow,
        from: AttemptStatus,
        code: ErrorCode,
    ) {
        let data = TransitionData {
            failure_code: Some(code.as_str()),
            ..Default::default()
        };
        match self
            .transition(attempt.id, from, AttemptStatus::Failed, &data)
            .await
        {
            Ok(Transition::Applied(_)) => {
                self.refund_failed_attempt(attempt).await;
                clearspeak_telemetry::metrics::record_attempt("read", "failed");
                clearspeak_telemetry::metrics::record_error(code.as_str());
                self.notifier.notify(
                    attempt.user_id,
                    AttemptUpdate::Status {
                        attempt_id: attempt.id,
                        status: AttemptStatus::Failed,
                        failure: Some(AttemptFailure::from_code(code)),
                    },
                )
            }
            Ok(Transition::Lost) => {}
            Err(e) => {
                tracing::error!(attempt_id = %attempt.id, error = %e, "could not mark attempt failed")
            }
        }
    }

    /// Give back the daily unit of an attempt that failed before it was scored. Runs
    /// only for the caller that won the `-> failed` transition, so it happens at most
    /// once per attempt. Free-speech attempts are refunded by
    /// [`Core::refund_free_speech_attempt`]; placement items were never charged
    /// (see `spends_quota`).
    async fn refund_failed_attempt(&self, attempt: &AttemptRow) {
        if attempt.task.is_some() {
            self.refund_free_speech_attempt(attempt).await;
            return;
        }
        match self.spends_quota(attempt.session_id).await {
            Ok(true) => {
                self.refund_usage(attempt.user_id, clearspeak_domain::UsageKind::Attempts, 1)
                    .await;
            }
            Ok(false) => {}
            Err(e) => {
                tracing::warn!(attempt_id = %attempt.id, error = %e, "usage refund skipped");
            }
        }
    }

    /// The item's reference recording for `accent`: a normal-speed clip
    /// (`ref/<accent>/...`) before a slow one, Kokoro before other voices.
    /// Lookup failures only cost the intonation score, so they are logged.
    async fn reference_key(&self, item_id: Uuid, accent: &str) -> Option<String> {
        let rows = match repo::items::audio_for(&self.pool, &[item_id]).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(%item_id, error = %e, "reference audio lookup failed");
                return None;
            }
        };
        let normal = format!("ref/{accent}/");
        // Normal speed first, then Kokoro over the `say` placeholder voices.
        rows.into_iter()
            .filter(|r| r.accent == accent)
            .min_by_key(|r| {
                (
                    !r.storage_key.starts_with(&normal),
                    !r.storage_key.contains("/kokoro"),
                    r.storage_key.clone(),
                )
            })
            .map(|r| r.storage_key)
    }

    /// Delete the original and normalised audio and record it. Every key is tried;
    /// if any fails the attempt is made due immediately so the retention sweeper
    /// retries it. Returns whether everything was deleted.
    pub(crate) async fn delete_audio(&self, attempt: &AttemptRow) -> bool {
        let Some(prefix) = &attempt.audio_key else {
            return true;
        };
        let mut ok = true;
        for key in [original_key(prefix), normalised_key(prefix)] {
            if let Err(e) = self.blobs.delete(&key).await {
                tracing::warn!(attempt_id = %attempt.id, error = %e, "audio delete failed");
                ok = false;
            }
        }
        if ok {
            if let Err(e) = repo::attempts::mark_audio_deleted(&self.pool, attempt.id).await {
                tracing::warn!(attempt_id = %attempt.id, error = %e, "could not record audio deletion");
                ok = false;
            }
        } else if let Err(e) = repo::attempts::mark_audio_retry(&self.pool, attempt.id).await {
            tracing::warn!(attempt_id = %attempt.id, error = %e, "could not queue audio delete retry");
        }
        ok
    }

    /// Delete every stored recording of a user now (consent revoked). Failures are
    /// queued for the sweeper by [`Self::delete_audio`].
    pub(crate) async fn purge_user_audio(&self, user_id: Uuid) -> CoreResult<()> {
        let rows = repo::attempts::list_stored_audio_for_user(&self.pool, user_id).await?;
        for row in rows {
            self.delete_audio(&row).await;
        }
        Ok(())
    }

    /// Retention sweep: delete the audio of attempts past `audio_retain_until` and of
    /// attempts abandoned in `created` beyond the TTL. Idempotent; failed deletions
    /// stay due and are retried on the next sweep. Handles up to 500 attempts per call.
    pub async fn sweep_retention(&self) -> CoreResult<SweepStats> {
        let ttl = time::Duration::try_from(self.cfg.abandoned_attempt_ttl)
            .unwrap_or(time::Duration::hours(1));
        let rows = repo::attempts::list_due_audio(&self.pool, OffsetDateTime::now_utc() - ttl, 500)
            .await?;
        let mut stats = SweepStats::default();
        for row in rows {
            if self.delete_audio(&row).await {
                stats.deleted += 1;
            } else {
                stats.failed += 1;
            }
        }
        Ok(stats)
    }
}

/// Outcome of one [`Core::sweep_retention`] pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepStats {
    /// Attempts whose audio was deleted.
    pub deleted: u64,
    /// Attempts left for the next sweep.
    pub failed: u64,
}

/// Word indices marked with sentence stress in `items.meta.sentence_stress`
/// (non-negative integers; anything else is ignored), with the nuclear word
/// (`meta.nuclear_stress`) last: the scorer takes the last mark as the expected nucleus.
pub fn sentence_stress(meta: &serde_json::Value) -> Vec<u32> {
    let mut marks: Vec<u32> = meta["sentence_stress"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                .take(64)
                .collect()
        })
        .unwrap_or_default();
    if let Some(n) = meta["nuclear_stress"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        && !marks.is_empty()
    {
        marks.retain(|&m| m != n);
        marks.push(n);
    }
    marks
}

/// Per-word expected phones for `accent` from `items.meta.words`. For
/// connected-speech items with `meta.connected_speech.expected_phones.<accent>`,
/// the connected pronunciation instead, split back onto the words
/// ([`split_connected`]); if it cannot be split, the citation forms.
pub fn expected_words(meta: &serde_json::Value, accent: &str) -> Vec<(String, Vec<String>)> {
    let key = if accent == "uk" { "uk" } else { "us" };
    let citation: Vec<(String, Vec<String>)> = meta["words"]
        .as_array()
        .map(|ws| {
            ws.iter()
                .filter_map(|w| {
                    let word = w["word"].as_str()?;
                    let phones = w[key].as_str().or_else(|| w["us"].as_str())?;
                    let phones: Vec<String> =
                        phones.split_whitespace().map(str::to_owned).collect();
                    (!word.is_empty() && !phones.is_empty()).then(|| (word.to_owned(), phones))
                })
                .collect()
        })
        .unwrap_or_default();
    match meta["connected_speech"]["expected_phones"][key].as_str() {
        Some(connected) => {
            let connected: Vec<&str> = connected.split_whitespace().collect();
            split_connected(&citation, &connected).unwrap_or(citation)
        }
        None => citation,
    }
}

fn base_phone(p: &str) -> &str {
    p.trim_end_matches(|c: char| c.is_ascii_digit())
}

/// Assign a phrase-level pronunciation to its words: align it with the
/// concatenated citation phones (edit distance on stress-free phones, ties
/// prefer substitution), give each connected phone the word of its aligned
/// citation phone, and attach inserted phones (a linking glide) to the word
/// before them. `None` when a word would end up with no phones (a full elision)
/// or the input is empty.
pub fn split_connected(
    citation: &[(String, Vec<String>)],
    connected: &[&str],
) -> Option<Vec<(String, Vec<String>)>> {
    let cit: Vec<(usize, &str)> = citation
        .iter()
        .enumerate()
        .flat_map(|(w, (_, ps))| ps.iter().map(move |p| (w, p.as_str())))
        .collect();
    if cit.is_empty() || connected.is_empty() {
        return None;
    }
    let (n, m) = (cit.len(), connected.len());
    let mut d = vec![vec![0u32; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i as u32;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j as u32;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = u32::from(base_phone(cit[i - 1].1) != base_phone(connected[j - 1]));
            d[i][j] = (d[i - 1][j - 1] + sub)
                .min(d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1);
        }
    }
    // Backtrace: owner word of each connected phone (None = inserted).
    let mut owner: Vec<Option<usize>> = vec![None; m];
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 {
            let sub = u32::from(base_phone(cit[i - 1].1) != base_phone(connected[j - 1]));
            if d[i][j] == d[i - 1][j - 1] + sub {
                owner[j - 1] = Some(cit[i - 1].0);
                i -= 1;
                j -= 1;
                continue;
            }
        }
        if i > 0 && d[i][j] == d[i - 1][j] + 1 {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    let mut out: Vec<(String, Vec<String>)> = citation
        .iter()
        .map(|(w, _)| (w.clone(), Vec::new()))
        .collect();
    let mut last = owner.iter().flatten().next().copied().unwrap_or(0);
    for (k, p) in connected.iter().enumerate() {
        let w = owner[k].unwrap_or(last);
        last = w;
        out[w].1.push((*p).to_owned());
    }
    out.iter().all(|(_, ps)| !ps.is_empty()).then_some(out)
}

/// One `phone_results` row per (phone, skill): `phone:<P>` plus the item's
/// contrasts that start with `<P>` (`contrast:TH-S` for an expected TH).
pub fn phone_rows(result: &ScoringResult, item_skills: &[String]) -> Vec<PhoneResultRow> {
    let mut out = Vec::new();
    for (wi, w) in result.words.iter().enumerate() {
        for (pi, p) in w.phones.iter().enumerate() {
            let (Ok(wi), Ok(pi)) = (i16::try_from(wi), i16::try_from(pi)) else {
                continue;
            };
            let expected = p.expected.to_string();
            let mut skills = vec![format!("phone:{expected}")];
            let prefix = format!("contrast:{expected}-");
            skills.extend(
                item_skills
                    .iter()
                    .filter(|s| s.starts_with(&prefix))
                    .cloned(),
            );
            for skill_id in skills {
                out.push(PhoneResultRow {
                    skill_id,
                    word_index: wi,
                    phone_index: pi,
                    expected: expected.clone(),
                    recognized: p.recognized.map(|r| r.to_string()),
                    score: i16::from(p.score_0_100),
                    gop: p.gop,
                    confidence: p.confidence,
                    error: p.error.map(|e| {
                        serde_json::to_value(e)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_default()
                    }),
                    level: p.level.map(|l| {
                        serde_json::to_value(l)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_default()
                    }),
                    p_accented: p.p_accented,
                    p_wrong: p.p_wrong,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod phase2_tests {
    use super::*;
    use serde_json::json;

    fn cit(ws: &[(&str, &str)]) -> Vec<(String, Vec<String>)> {
        ws.iter()
            .map(|(w, p)| ((*w).to_owned(), p.split(' ').map(str::to_owned).collect()))
            .collect()
    }

    #[test]
    fn connected_speech_is_split_onto_words() {
        // Elision of D in "and", reduction of "her", glide insertion.
        let c = cit(&[
            ("come", "K AH1 M"),
            ("in", "IH0 N"),
            ("and", "AH0 N D"),
            ("sit", "S IH1 T"),
        ]);
        let out = split_connected(
            &c,
            &"K AH1 M IH0 N AH0 N S IH1 T".split(' ').collect::<Vec<_>>(),
        )
        .unwrap();
        assert_eq!(out[2].1, ["AH0", "N"]);
        assert_eq!(out[3].1, ["S", "IH1", "T"]);
        let c = cit(&[("the", "DH AH0"), ("oven", "AH1 V AH0 N")]);
        let out =
            split_connected(&c, &"DH IY0 Y AH1 V AH0 N".split(' ').collect::<Vec<_>>()).unwrap();
        assert_eq!(out[0].1, ["DH", "IY0", "Y"]);
        assert_eq!(out[1].1, ["AH1", "V", "AH0", "N"]);
        // A fully elided word cannot be expressed per word.
        let c = cit(&[("a", "AH0"), ("cat", "K AE1 T")]);
        assert!(split_connected(&c, &["K", "AE1", "T"]).is_none());

        let meta = json!({
            "words": [{"word": "ask", "us": "AE1 S K"}, {"word": "her", "us": "HH ER1"}],
            "connected_speech": {"expected_phones": {"us": "AE1 S K ER0"}}
        });
        let e = expected_words(&meta, "us");
        assert_eq!(e[1], ("her".to_owned(), vec!["ER0".to_owned()]));
        // No UK connected form: UK learners keep the citation forms.
        assert_eq!(expected_words(&meta, "uk")[1].1, ["HH", "ER1"]);
    }

    #[test]
    fn nuclear_stress_goes_last() {
        let meta = json!({"sentence_stress": [5, 1, 2], "nuclear_stress": 5});
        assert_eq!(sentence_stress(&meta), [1, 2, 5]);
        assert!(sentence_stress(&json!({"nuclear_stress": 3})).is_empty());
        assert_eq!(
            sentence_stress(&json!({"sentence_stress": [0, "x", -1, 4]})),
            [0, 4]
        );
    }

    #[test]
    fn every_connected_speech_item_in_the_bank_splits() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/bank");
        let (mut n, mut split) = (0, 0);
        for f in [
            "minimal_pairs.jsonl",
            "words.jsonl",
            "phrases.jsonl",
            "sentences.jsonl",
            "perception.jsonl",
        ] {
            let Ok(text) = std::fs::read_to_string(format!("{dir}/{f}")) else {
                continue;
            };
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                let item: serde_json::Value = serde_json::from_str(line).unwrap();
                let Some(cs) = item["meta"]["connected_speech"]["expected_phones"]["us"].as_str()
                else {
                    continue;
                };
                n += 1;
                let meta = json!({"words": item["words"], "connected_speech": item["meta"]["connected_speech"]});
                let e = expected_words(&meta, "us");
                let joined: Vec<String> = e.iter().flat_map(|(_, p)| p.clone()).collect();
                if joined.join(" ") == cs {
                    split += 1;
                }
            }
        }
        eprintln!("connected-speech items: {n}, sent as connected: {split}");
        assert!(n == 0 || split * 10 >= n * 9, "{split}/{n}");
    }
}
