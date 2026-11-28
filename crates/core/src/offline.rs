//! Offline attempt uploads (Phase 4, interface 2): `POST /v1/attempts/batch`.
//!
//! Each entry goes through the normal multipart attempt pipeline (so the server always
//! re-scores), under an idempotency key derived from `client_attempt_id`. The link
//! `(user, client_attempt_id) -> attempt` is stored so a retry returns the same attempt, and
//! the on-device `local_result` is kept next to it for comparison only.

use std::collections::{HashMap, HashSet};

use bytes::Bytes;
use clearspeak_store::repo;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::attempts::MultipartAttempt;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::lifecycle::status_str;

/// Most attempts in one batch.
pub const MAX_BATCH: usize = 20;
/// Largest accepted `local_result` (serialised).
pub const MAX_LOCAL_RESULT_BYTES: usize = 64 * 1024;
/// How far in the future `recorded_at` may be (clock skew).
const MAX_FUTURE: time::Duration = time::Duration::minutes(10);

/// One entry of the `attempts` JSON part.
#[derive(Debug, Clone, Deserialize)]
pub struct OfflineAttemptIn {
    /// Client-generated UUID, the idempotency key.
    pub client_attempt_id: Uuid,
    /// Item practised.
    pub item_id: Uuid,
    /// When it was recorded on the device.
    #[serde(with = "time::serde::rfc3339")]
    pub recorded_at: OffsetDateTime,
    /// On-device verdicts; stored for comparison, never shown as final.
    #[serde(default)]
    pub local_result: Option<serde_json::Value>,
}

/// An audio part of the batch.
#[derive(Debug, Clone)]
pub struct OfflineAudio {
    /// Content type of the part.
    pub content_type: String,
    /// The recording.
    pub bytes: Bytes,
}

/// The wire status of an entry that was not accepted.
pub const STATUS_REJECTED: &str = "rejected";

/// Why an entry was not accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineError {
    /// Machine-readable code from the error catalogue.
    pub code: String,
    /// Human-readable detail.
    pub detail: String,
    /// `true` when the same entry may succeed later (rate limit, transient failure).
    pub retryable: bool,
}

/// One result of the batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineResult {
    /// Echo of the client ID.
    pub client_attempt_id: Uuid,
    /// The server attempt (`None` when rejected).
    pub attempt_id: Option<Uuid>,
    /// The attempt's status (`uploaded`, `scoring`, `scored`, `failed`) or `rejected`.
    pub status: String,
    /// Set when `status` is `rejected`, else `null`.
    pub error: Option<OfflineError>,
}

fn rejected(id: Uuid, e: &CoreError) -> OfflineResult {
    OfflineResult {
        client_attempt_id: id,
        attempt_id: None,
        status: STATUS_REJECTED.to_owned(),
        error: Some(OfflineError {
            code: e.code.as_str().to_owned(),
            detail: e
                .detail
                .clone()
                .unwrap_or_else(|| e.code.learner_detail().to_owned()),
            retryable: matches!(
                e.code,
                ErrorCode::RateLimited | ErrorCode::Internal | ErrorCode::InvalidState
            ),
        }),
    }
}

/// The multipart part name that carries the audio of a client attempt.
pub fn audio_part_name(id: Uuid) -> String {
    format!("audio_{id}")
}

impl Core {
    /// `POST /v1/attempts/batch`. The whole request is rejected for a malformed batch;
    /// otherwise each entry gets its own result, in request order.
    pub async fn submit_offline_batch(
        self: &std::sync::Arc<Self>,
        user_id: Uuid,
        attempts: Vec<OfflineAttemptIn>,
        mut audio: HashMap<Uuid, OfflineAudio>,
    ) -> CoreResult<Vec<OfflineResult>> {
        if attempts.is_empty() || attempts.len() > MAX_BATCH {
            return Err(CoreError::field(
                "/attempts",
                if attempts.is_empty() {
                    "too_small"
                } else {
                    "too_large"
                },
                "Send 1 to 20 attempts per batch.",
            ));
        }
        let mut seen = HashSet::new();
        for (i, a) in attempts.iter().enumerate() {
            if !seen.insert(a.client_attempt_id) {
                return Err(CoreError::field(
                    &format!("/attempts/{i}/client_attempt_id"),
                    "duplicate",
                    "Each client_attempt_id may appear once per batch.",
                ));
            }
            if let Some(l) = &a.local_result {
                let size = serde_json::to_vec(l).map_or(usize::MAX, |v| v.len());
                if !l.is_object() || size > MAX_LOCAL_RESULT_BYTES {
                    return Err(CoreError::field(
                        &format!("/attempts/{i}/local_result"),
                        "invalid",
                        "Must be a JSON object of at most 64 KiB.",
                    ));
                }
            }
        }
        let now = OffsetDateTime::now_utc();
        let mut out = Vec::with_capacity(attempts.len());
        for a in attempts {
            let id = a.client_attempt_id;
            let r = self
                .offline_one(user_id, a, audio.remove(&id), now)
                .await
                .unwrap_or_else(|e| rejected(id, &e));
            out.push(r);
        }
        Ok(out)
    }

    async fn offline_one(
        self: &std::sync::Arc<Self>,
        user_id: Uuid,
        a: OfflineAttemptIn,
        audio: Option<OfflineAudio>,
        now: OffsetDateTime,
    ) -> CoreResult<OfflineResult> {
        let id = a.client_attempt_id;
        // A retry of an attempt that was already stored: same attempt, no new scoring.
        if let Some(attempt_id) = repo::mobile::offline_get(&self.pool, user_id, id).await? {
            return self.offline_result(user_id, id, attempt_id).await;
        }
        if a.recorded_at > now + MAX_FUTURE {
            return Err(CoreError::with_detail(
                ErrorCode::ValidationFailed,
                "recorded_at is in the future.",
            ));
        }
        let audio = audio.ok_or_else(|| {
            CoreError::with_detail(
                ErrorCode::ValidationFailed,
                format!("Missing audio part `{}`.", audio_part_name(id)),
            )
        })?;
        let key = format!("offline-{id}");
        let created = self
            .create_attempt_multipart(
                user_id,
                MultipartAttempt {
                    item_id: a.item_id,
                    session_id: None,
                    content_type: audio.content_type,
                    bytes: audio.bytes,
                },
                Some(&key),
            )
            .await?;
        let attempt_id = created.body.attempt_id;
        repo::mobile::offline_insert(
            &self.pool,
            user_id,
            id,
            attempt_id,
            a.recorded_at,
            a.local_result.as_ref(),
        )
        .await?;
        // A concurrent duplicate may have linked first; report whatever is stored.
        let linked = repo::mobile::offline_get(&self.pool, user_id, id)
            .await?
            .unwrap_or(attempt_id);
        self.offline_result(user_id, id, linked).await
    }

    async fn offline_result(
        &self,
        user_id: Uuid,
        client_attempt_id: Uuid,
        attempt_id: Uuid,
    ) -> CoreResult<OfflineResult> {
        let row = repo::attempts::get_owned(&self.pool, attempt_id, user_id)
            .await?
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound))?;
        let status = crate::lifecycle::parse_status(&row.status)?;
        Ok(OfflineResult {
            client_attempt_id,
            attempt_id: Some(attempt_id),
            status: status_str(status).to_owned(),
            error: None,
        })
    }
}
