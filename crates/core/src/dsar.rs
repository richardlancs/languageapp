//! Data-subject requests (P3-SEC-1 wiring): export my data, delete my account.
//!
//! Core authenticates every request (password, or a sign-in within the last 10 minutes
//! for accounts without one);
//! the jobs themselves belong to `clearspeak_dsar::DsarService`.

use clearspeak_domain::{DsarJob, DsarKind};
use clearspeak_store::repo;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::security::{dummy_hash, verify_password};
use clearspeak_dsar::DsarError;
use clearspeak_events::{DsarCompleted, Event};

/// Recent sign-in window for accounts without a password.
const REAUTH_WINDOW_S: i64 = 600;

/// `DsarRequest`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DsarRequest {
    /// Export or delete.
    pub kind: DsarKind,
    /// Account password (delete on password accounts).
    #[serde(default)]
    pub password: Option<String>,
}

/// `DsarJob` as served (no `user_id`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsarJobView {
    /// ID.
    pub id: Uuid,
    /// Kind.
    pub kind: DsarKind,
    /// Status.
    pub status: clearspeak_domain::DsarStatus,
    /// Requested.
    #[serde(with = "time::serde::rfc3339")]
    pub requested_at: OffsetDateTime,
    /// Deletion date.
    #[serde(with = "time::serde::rfc3339::option")]
    pub scheduled_for: Option<OffsetDateTime>,
    /// Finished.
    #[serde(with = "time::serde::rfc3339::option")]
    pub completed_at: Option<OffsetDateTime>,
    /// Export link expiry.
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    /// Archive size.
    pub size_bytes: Option<u64>,
}

impl From<DsarJob> for DsarJobView {
    fn from(j: DsarJob) -> Self {
        DsarJobView {
            id: j.id,
            kind: j.kind,
            status: j.status,
            requested_at: j.requested_at,
            scheduled_for: j.scheduled_for,
            completed_at: j.completed_at,
            expires_at: j.expires_at,
            size_bytes: j.size_bytes,
        }
    }
}

fn map(e: DsarError) -> CoreError {
    match e {
        DsarError::InvalidState(m) => CoreError::with_detail(
            ErrorCode::InvalidState,
            if m.contains("registered again") {
                "The email address was registered again; the deletion cannot be cancelled."
            } else {
                "A request of this kind is already open, or this request cannot be changed now."
            },
        ),
        DsarError::NotFound => CoreError::new(ErrorCode::NotFound),
        DsarError::Storage(m) => CoreError::internal(m),
    }
}

/// `clearspeak_dsar::CompletionSink` over the transactional outbox: `dsar.completed`
/// (dedupe key `dsar.completed:<job_id>`, so a repeated call is harmless).
pub struct OutboxSink(pub clearspeak_store::PgPool);

#[async_trait::async_trait]
impl clearspeak_dsar::CompletionSink for OutboxSink {
    async fn completed(
        &self,
        user_id: Uuid,
        job_id: Uuid,
        kind: DsarKind,
        at: OffsetDateTime,
    ) -> Result<(), DsarError> {
        crate::outbox::enqueue(
            &self.0,
            &Event::DsarCompleted(DsarCompleted {
                user_id,
                job_id,
                kind,
                ts: at,
            }),
        )
        .await
        .map_err(|e| DsarError::Storage(e.to_string()))
    }
}

impl Core {
    /// `GET /v1/me/dsar`.
    pub async fn dsar_list(&self, user_id: Uuid) -> CoreResult<Vec<DsarJobView>> {
        Ok(self
            .dsar
            .list(user_id)
            .await
            .map_err(map)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// `POST /v1/me/dsar`. `session_id` is the caller's session (re-auth check).
    pub async fn dsar_create(
        &self,
        user_id: Uuid,
        session_id: Uuid,
        req: DsarRequest,
    ) -> CoreResult<DsarJobView> {
        if let Some(p) = &req.password
            && p.len() > 256
        {
            return Err(CoreError::field(
                "/password",
                "too_long",
                "At most 256 characters.",
            ));
        }
        // Both kinds re-authenticate (security review F-08): an export holds every
        // recording and the profile.
        {
            self.limits
                .login_account
                .allow(&format!("dsar:{user_id}"))
                .map_err(CoreError::rate_limited)?;
            let user = repo::users::find_by_id(&self.pool, user_id)
                .await?
                .ok_or_else(|| CoreError::new(ErrorCode::Unauthenticated))?;
            match (&user.password_hash, &req.password) {
                (Some(hash), Some(p)) => {
                    if !verify_password(p, hash) {
                        return Err(CoreError::with_detail(
                            ErrorCode::ReauthRequired,
                            "The password is not correct.",
                        ));
                    }
                }
                (Some(_), None) => {
                    let _ = verify_password("", dummy_hash());
                    return Err(CoreError::with_detail(
                        ErrorCode::ReauthRequired,
                        "Enter your password to continue.",
                    ));
                }
                (None, _) => {
                    let (created,): (OffsetDateTime,) =
                        sqlx::query_as("SELECT created_at FROM auth_sessions WHERE id = $1")
                            .bind(session_id)
                            .fetch_one(&self.pool)
                            .await?;
                    if (OffsetDateTime::now_utc() - created).whole_seconds() > REAUTH_WINDOW_S {
                        return Err(CoreError::with_detail(
                            ErrorCode::ReauthRequired,
                            "Sign in again, then make the request within 10 minutes.",
                        ));
                    }
                }
            }
        }
        // request_delete blocks the account and revokes every session atomically.
        let job = match req.kind {
            DsarKind::Export => self.dsar.request_export(user_id).await,
            DsarKind::Delete => self.dsar.request_delete(user_id).await,
        }
        .map_err(map)?;
        Ok(job.into())
    }

    /// `GET /v1/me/dsar/{job_id}`.
    pub async fn dsar_get(&self, user_id: Uuid, job_id: Uuid) -> CoreResult<DsarJobView> {
        Ok(self.dsar.get(user_id, job_id).await.map_err(map)?.into())
    }

    /// `POST /v1/me/dsar/{job_id}/cancel`.
    pub async fn dsar_cancel(&self, user_id: Uuid, job_id: Uuid) -> CoreResult<DsarJobView> {
        Ok(self.dsar.cancel(user_id, job_id).await.map_err(map)?.into())
    }

    /// `GET /v1/me/dsar/{job_id}/download`: the presigned URL to redirect to.
    pub async fn dsar_download(&self, user_id: Uuid, job_id: Uuid) -> CoreResult<String> {
        self.dsar.download_url(user_id, job_id).await.map_err(map)
    }
}
