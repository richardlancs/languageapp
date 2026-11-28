//! Job persistence (`dsar_jobs`) and the public service facade the gateway calls.

use std::sync::Arc;
use std::time::Duration;

use clearspeak_blobstore::BlobStore;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::worker::{
    CompletionSink, CorpusPurger, NoopCorpusPurger, NoopProviderEraser, NoopSink, ProviderEraser,
};
use crate::{
    DELETE_GRACE_DAYS, DOWNLOAD_URL_TTL_SECS, DsarError, DsarJob, DsarKind, DsarStatus,
    EXPORT_LINK_TTL_HOURS,
};

pub(crate) fn db(e: sqlx::Error) -> DsarError {
    DsarError::Storage(format!("database: {e}"))
}

/// Settings. `hash_salt` is a secret (`DSAR_HASH_SALT`, at least 16 characters): it keys
/// the pseudonymous `user_id_hash` that stays after an erasure.
#[derive(Clone)]
pub struct DsarConfig {
    /// Salt for `user_id_hash`.
    pub hash_salt: String,
    /// Days between a delete request and the hard delete.
    pub grace_days: u32,
    /// Hours an export stays downloadable.
    pub link_ttl_hours: u32,
    /// Jobs claimed per worker pass.
    pub batch: i64,
    /// A `running` job older than this is considered abandoned and retried.
    pub lease: Duration,
}

impl std::fmt::Debug for DsarConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DsarConfig")
            .field("hash_salt", &"<redacted>")
            .field("grace_days", &self.grace_days)
            .field("link_ttl_hours", &self.link_ttl_hours)
            .finish()
    }
}

impl DsarConfig {
    /// Defaults from the frozen constants; `hash_salt` must be at least 16 characters.
    pub fn new(hash_salt: impl Into<String>) -> Result<Self, DsarError> {
        let hash_salt = hash_salt.into();
        if hash_salt.len() < 16 {
            return Err(DsarError::Storage(
                "DSAR_HASH_SALT must be at least 16 characters".into(),
            ));
        }
        Ok(Self {
            hash_salt,
            grace_days: DELETE_GRACE_DAYS,
            link_ttl_hours: EXPORT_LINK_TTL_HOURS,
            batch: 5,
            lease: Duration::from_secs(15 * 60),
        })
    }

    /// Reads `DSAR_HASH_SALT`.
    pub fn from_env() -> Result<Self, DsarError> {
        let salt = std::env::var("DSAR_HASH_SALT")
            .map_err(|_| DsarError::Storage("DSAR_HASH_SALT is not set".into()))?;
        Self::new(salt)
    }
}

/// The DSAR facade: request, cancel, read and download jobs (gateway side) and run the
/// worker passes (see [`DsarService::run_once`]).
#[derive(Clone)]
pub struct DsarService {
    pub(crate) pool: PgPool,
    pub(crate) blobs: Arc<dyn BlobStore>,
    pub(crate) cfg: DsarConfig,
    pub(crate) sink: Arc<dyn CompletionSink>,
    pub(crate) purger: Arc<dyn CorpusPurger>,
    pub(crate) eraser: Arc<dyn ProviderEraser>,
}

pub(crate) fn kind_str(k: DsarKind) -> &'static str {
    match k {
        DsarKind::Export => "export",
        DsarKind::Delete => "delete",
    }
}

pub(crate) fn status_str(s: DsarStatus) -> &'static str {
    match s {
        DsarStatus::Scheduled => "scheduled",
        DsarStatus::Queued => "queued",
        DsarStatus::Running => "running",
        DsarStatus::Ready => "ready",
        DsarStatus::Completed => "completed",
        DsarStatus::Cancelled => "cancelled",
        DsarStatus::Failed => "failed",
    }
}

fn parse_kind(s: &str) -> Result<DsarKind, DsarError> {
    match s {
        "export" => Ok(DsarKind::Export),
        "delete" => Ok(DsarKind::Delete),
        o => Err(DsarError::Storage(format!("unknown kind {o}"))),
    }
}

fn parse_status(s: &str) -> Result<DsarStatus, DsarError> {
    Ok(match s {
        "scheduled" => DsarStatus::Scheduled,
        "queued" => DsarStatus::Queued,
        "running" => DsarStatus::Running,
        "ready" => DsarStatus::Ready,
        "completed" => DsarStatus::Completed,
        "cancelled" => DsarStatus::Cancelled,
        "failed" => DsarStatus::Failed,
        o => return Err(DsarError::Storage(format!("unknown status {o}"))),
    })
}

/// A job row with the worker-only columns.
#[derive(Debug, Clone)]
pub(crate) struct JobRow {
    pub job: DsarJob,
    pub attempts: i32,
    pub archive_key: Option<String>,
    pub consent_evidence_set: bool,
}

impl FromRow<'_, PgRow> for JobRow {
    fn from_row(r: &PgRow) -> Result<Self, sqlx::Error> {
        let kind: String = r.try_get("kind")?;
        let status: String = r.try_get("status")?;
        let dec = |e: DsarError| sqlx::Error::Decode(e.to_string().into());
        let size: Option<i64> = r.try_get("size_bytes")?;
        let user: Option<Uuid> = r.try_get("user_id")?;
        let evidence: Option<serde_json::Value> = r.try_get("consent_evidence")?;
        Ok(JobRow {
            job: DsarJob {
                id: r.try_get("id")?,
                // A scrubbed (post-erasure) job has no user id; the nil UUID is never a real user.
                user_id: user.unwrap_or(Uuid::nil()),
                kind: parse_kind(&kind).map_err(dec)?,
                status: parse_status(&status).map_err(dec)?,
                requested_at: r.try_get("requested_at")?,
                scheduled_for: r.try_get("scheduled_for")?,
                completed_at: r.try_get("completed_at")?,
                expires_at: r.try_get("expires_at")?,
                size_bytes: size.map(|s| s as u64),
            },
            attempts: r.try_get("attempts")?,
            archive_key: r.try_get("archive_key")?,
            consent_evidence_set: evidence.is_some(),
        })
    }
}

pub(crate) const JOB_COLS: &str = "id, user_id, kind, status, requested_at, scheduled_for, \
    completed_at, expires_at, size_bytes, attempts, archive_key, consent_evidence";

impl DsarService {
    /// New service with no event sink and no corpus purger (see the `with_*` methods).
    pub fn new(pool: PgPool, blobs: Arc<dyn BlobStore>, cfg: DsarConfig) -> Self {
        Self {
            pool,
            blobs,
            cfg,
            sink: Arc::new(NoopSink),
            purger: Arc::new(NoopCorpusPurger),
            eraser: Arc::new(NoopProviderEraser),
        }
    }

    /// Where `dsar.completed` goes (the gateway adapts its event bus).
    pub fn with_sink(mut self, sink: Arc<dyn CompletionSink>) -> Self {
        self.sink = sink;
        self
    }

    /// Who purges the training corpus for an erased user.
    pub fn with_corpus_purger(mut self, p: Arc<dyn CorpusPurger>) -> Self {
        self.purger = p;
        self
    }

    /// Who erases the learner at the payment provider (Stripe customer and subscription).
    pub fn with_provider_eraser(mut self, e: Arc<dyn ProviderEraser>) -> Self {
        self.eraser = e;
        self
    }

    /// Salted SHA-256 of the user id, lower-case hex.
    pub fn user_hash(&self, user: Uuid) -> String {
        let mut h = Sha256::new();
        h.update(self.cfg.hash_salt.as_bytes());
        h.update(b"|");
        h.update(user.as_bytes());
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Queue an export. `InvalidState` when one is already open.
    pub async fn request_export(&self, user: Uuid) -> Result<DsarJob, DsarError> {
        self.ensure_user(user).await?;
        self.insert_job(user, DsarKind::Export, DsarStatus::Queued, None)
            .await
    }

    /// Schedule a deletion `grace_days` from now, block the account and revoke every
    /// session, atomically. `InvalidState` when one is already open.
    pub async fn request_delete(&self, user: Uuid) -> Result<DsarJob, DsarError> {
        let now = OffsetDateTime::now_utc();
        let when = now + time::Duration::days(i64::from(self.cfg.grace_days));
        let mut tx = self.pool.begin().await.map_err(db)?;
        let found = sqlx::query_scalar::<_, Uuid>(
            "UPDATE users SET deleted_at = COALESCE(deleted_at, $2) WHERE id = $1 RETURNING id",
        )
        .bind(user)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        if found.is_none() {
            return Err(DsarError::NotFound);
        }
        let job = self
            .insert_job_tx(
                &mut tx,
                user,
                DsarKind::Delete,
                DsarStatus::Scheduled,
                Some(when),
            )
            .await?;
        sqlx::query(
            "UPDATE auth_sessions SET revoked_at = $2 WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(job)
    }

    /// Cancel a `scheduled` delete of this learner and unblock the account.
    pub async fn cancel(&self, user: Uuid, job_id: Uuid) -> Result<DsarJob, DsarError> {
        let mut tx = self.pool.begin().await.map_err(db)?;
        let row: Option<JobRow> = sqlx::query_as(&format!(
            "SELECT {JOB_COLS} FROM dsar_jobs WHERE id = $1 AND user_id = $2 FOR UPDATE"
        ))
        .bind(job_id)
        .bind(user)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        let row = row.ok_or(DsarError::NotFound)?;
        if row.job.kind != DsarKind::Delete || row.job.status != DsarStatus::Scheduled {
            return Err(DsarError::InvalidState(
                "only a scheduled deletion can be cancelled".into(),
            ));
        }
        let updated: JobRow = sqlx::query_as(&format!(
            "UPDATE dsar_jobs SET status = 'cancelled', completed_at = now() WHERE id = $1 \
             RETURNING {JOB_COLS}"
        ))
        .bind(job_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
        // The live-email unique index ignores accounts pending deletion, so the address may
        // have been registered again during the grace period.
        match sqlx::query("UPDATE users SET deleted_at = NULL WHERE id = $1")
            .bind(user)
            .execute(&mut *tx)
            .await
        {
            Ok(_) => {}
            Err(sqlx::Error::Database(d)) if d.is_unique_violation() => {
                return Err(DsarError::InvalidState(
                    "the email address was registered again; the deletion cannot be cancelled"
                        .into(),
                ));
            }
            Err(e) => return Err(db(e)),
        }
        tx.commit().await.map_err(db)?;
        Ok(updated.job)
    }

    /// One of the learner's jobs.
    pub async fn get(&self, user: Uuid, job_id: Uuid) -> Result<DsarJob, DsarError> {
        let row: Option<JobRow> = sqlx::query_as(&format!(
            "SELECT {JOB_COLS} FROM dsar_jobs WHERE id = $1 AND user_id = $2"
        ))
        .bind(job_id)
        .bind(user)
        .fetch_optional(&self.pool)
        .await
        .map_err(db)?;
        row.map(|r| r.job).ok_or(DsarError::NotFound)
    }

    /// The learner's jobs, newest first.
    pub async fn list(&self, user: Uuid) -> Result<Vec<DsarJob>, DsarError> {
        let rows: Vec<JobRow> = sqlx::query_as(&format!(
            "SELECT {JOB_COLS} FROM dsar_jobs WHERE user_id = $1 ORDER BY requested_at DESC LIMIT 100"
        ))
        .bind(user)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        Ok(rows.into_iter().map(|r| r.job).collect())
    }

    /// Presigned URL (5 minutes) for a `ready`, unexpired export of this learner.
    /// `NotFound` for anything else, including another learner's job.
    pub async fn download_url(&self, user: Uuid, job_id: Uuid) -> Result<String, DsarError> {
        self.download_url_at(user, job_id, OffsetDateTime::now_utc())
            .await
    }

    pub(crate) async fn download_url_at(
        &self,
        user: Uuid,
        job_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<String, DsarError> {
        let row: Option<JobRow> = sqlx::query_as(&format!(
            "SELECT {JOB_COLS} FROM dsar_jobs WHERE id = $1 AND user_id = $2"
        ))
        .bind(job_id)
        .bind(user)
        .fetch_optional(&self.pool)
        .await
        .map_err(db)?;
        let row = row.ok_or(DsarError::NotFound)?;
        let live = row.job.kind == DsarKind::Export
            && row.job.status == DsarStatus::Ready
            && row.job.expires_at.is_some_and(|e| e > now);
        let key = row
            .archive_key
            .filter(|_| live)
            .ok_or(DsarError::NotFound)?;
        self.blobs
            .presign_get(&key, Duration::from_secs(DOWNLOAD_URL_TTL_SECS))
            .await
            .map_err(|e| DsarError::Storage(format!("presign: {e}")))
    }

    async fn ensure_user(&self, user: Uuid) -> Result<(), DsarError> {
        let ok: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE id = $1")
            .bind(user)
            .fetch_optional(&self.pool)
            .await
            .map_err(db)?;
        ok.map(|_| ()).ok_or(DsarError::NotFound)
    }

    async fn insert_job(
        &self,
        user: Uuid,
        kind: DsarKind,
        status: DsarStatus,
        scheduled_for: Option<OffsetDateTime>,
    ) -> Result<DsarJob, DsarError> {
        let mut tx = self.pool.begin().await.map_err(db)?;
        let j = self
            .insert_job_tx(&mut tx, user, kind, status, scheduled_for)
            .await?;
        tx.commit().await.map_err(db)?;
        Ok(j)
    }

    async fn insert_job_tx(
        &self,
        tx: &mut sqlx::PgConnection,
        user: Uuid,
        kind: DsarKind,
        status: DsarStatus,
        scheduled_for: Option<OffsetDateTime>,
    ) -> Result<DsarJob, DsarError> {
        let res: Result<JobRow, sqlx::Error> = sqlx::query_as(&format!(
            "INSERT INTO dsar_jobs (user_id, user_id_hash, kind, status, scheduled_for) \
             VALUES ($1, $2, $3, $4, $5) RETURNING {JOB_COLS}"
        ))
        .bind(user)
        .bind(self.user_hash(user))
        .bind(kind_str(kind))
        .bind(status_str(status))
        .bind(scheduled_for)
        .fetch_one(tx)
        .await;
        match res {
            Ok(r) => Ok(r.job),
            Err(sqlx::Error::Database(d)) if d.is_unique_violation() => Err(
                DsarError::InvalidState(format!("a {} request is already open", kind_str(kind))),
            ),
            Err(e) => Err(db(e)),
        }
    }
}
