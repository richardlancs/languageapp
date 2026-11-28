//! The worker loop: claims due jobs, runs them, retries failures, expires exports and
//! publishes `dsar.completed` (at least once).

use std::time::Duration;

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::repo::{JOB_COLS, JobRow, db};
use crate::{DsarError, DsarJob, DsarKind, DsarService, MAX_JOB_ATTEMPTS};

/// Receives `dsar.completed` (the gateway adapts its event bus; consumers purge on
/// `kind: delete`). Must be idempotent: delivery is at least once.
#[async_trait]
pub trait CompletionSink: Send + Sync {
    /// A job finished (export ready, or deletion verified).
    async fn completed(
        &self,
        user_id: Uuid,
        job_id: Uuid,
        kind: DsarKind,
        at: OffsetDateTime,
    ) -> Result<(), DsarError>;
}

/// Drops events (default; tests and tools).
pub struct NoopSink;

#[async_trait]
impl CompletionSink for NoopSink {
    async fn completed(
        &self,
        _user_id: Uuid,
        _job_id: Uuid,
        _kind: DsarKind,
        _at: OffsetDateTime,
    ) -> Result<(), DsarError> {
        Ok(())
    }
}

/// Deletes the training-corpus copies of an erased learner's audio
/// (`docs/security/training-data-filter.md` section 4). The owner of the
/// `training_export_items` tables implements this; it must be idempotent.
#[async_trait]
pub trait CorpusPurger: Send + Sync {
    /// Purge everything in the training corpus that came from `user_id`; returns how many items.
    async fn purge_user(&self, user_id: Uuid) -> Result<u64, DsarError>;
}

/// No training corpus exists yet.
pub struct NoopCorpusPurger;

#[async_trait]
impl CorpusPurger for NoopCorpusPurger {
    async fn purge_user(&self, _user_id: Uuid) -> Result<u64, DsarError> {
        Ok(0)
    }
}

/// Erases the learner at external processors that hold their data (the payment provider:
/// cancel the subscription so billing stops, delete the customer record). Called with the
/// provider customer ids found in `billing_customers`, before any local row is removed, so a
/// failure leaves the local mapping in place for the retry. Must be idempotent (a customer
/// that is already gone is success).
#[async_trait]
pub trait ProviderEraser: Send + Sync {
    /// Erase `provider_customer_ids` (may be empty) belonging to `user_id`.
    async fn erase(&self, user_id: Uuid, provider_customer_ids: &[String])
    -> Result<(), DsarError>;
}

/// No external processors configured (tests; local stripe-mock needs no erasure).
pub struct NoopProviderEraser;

#[async_trait]
impl ProviderEraser for NoopProviderEraser {
    async fn erase(&self, _user_id: Uuid, _ids: &[String]) -> Result<(), DsarError> {
        Ok(())
    }
}

/// What one worker pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RunReport {
    /// Exports built.
    pub exports_ready: u32,
    /// Deletions finished and verified.
    pub deletes_completed: u32,
    /// Jobs that failed this pass (will be retried up to `MAX_JOB_ATTEMPTS`).
    pub failed: u32,
    /// Export archives removed after expiry.
    pub exports_expired: u32,
    /// Completion events published.
    pub events_published: u32,
}

impl DsarService {
    /// One worker pass at time `now`: claim due jobs, run them, expire old exports,
    /// publish pending events. Safe to run from several processes at once.
    pub async fn run_once(&self, now: OffsetDateTime) -> Result<RunReport, DsarError> {
        let mut report = RunReport::default();
        for row in self.claim(now).await? {
            let (id, kind) = (row.job.id, row.job.kind);
            let res = match kind {
                DsarKind::Export => self.run_export(&row, now).await,
                DsarKind::Delete => self.run_delete(&row, now).await,
            };
            match (res, kind) {
                (Ok(()), DsarKind::Export) => report.exports_ready += 1,
                (Ok(()), DsarKind::Delete) => report.deletes_completed += 1,
                (Err(e), _) => {
                    report.failed += 1;
                    self.record_failure(id, row.attempts, &e, now).await?;
                }
            }
        }
        report.exports_expired = self.expire_exports(now).await?;
        report.events_published = self.publish_pending(now).await?;
        Ok(report)
    }

    /// Run [`DsarService::run_once`] every `every` until `stop` resolves.
    pub async fn run_forever(&self, every: Duration, mut stop: tokio::sync::watch::Receiver<bool>) {
        loop {
            match self.run_once(OffsetDateTime::now_utc()).await {
                Ok(r) => tracing::debug!(?r, "dsar pass"),
                Err(e) => tracing::error!(error = %e, "dsar pass failed"),
            }
            tokio::select! {
                _ = tokio::time::sleep(every) => {}
                _ = stop.changed() => return,
            }
        }
    }

    /// Atomically move due jobs to `running` (SKIP LOCKED: concurrent workers get different jobs).
    async fn claim(&self, now: OffsetDateTime) -> Result<Vec<JobRow>, DsarError> {
        let lease_cut = now
            - time::Duration::try_from(self.cfg.lease)
                .map_err(|e| DsarError::Storage(e.to_string()))?;
        sqlx::query_as(&format!(
            "UPDATE dsar_jobs SET status = 'running', started_at = $1, attempts = attempts + 1 \
              WHERE id IN ( \
                SELECT id FROM dsar_jobs WHERE user_id IS NOT NULL AND ( \
                     (kind = 'export' AND status = 'queued') \
                  OR (kind = 'delete' AND status = 'scheduled' AND scheduled_for <= $1) \
                  OR (status = 'failed' AND attempts < $3 AND next_attempt_at <= $1) \
                  OR (status = 'running' AND started_at < $2 AND attempts < $3)) \
                ORDER BY requested_at LIMIT $4 FOR UPDATE SKIP LOCKED) \
              RETURNING {JOB_COLS}"
        ))
        .bind(now)
        .bind(lease_cut)
        .bind(MAX_JOB_ATTEMPTS)
        .bind(self.cfg.batch)
        .fetch_all(&self.pool)
        .await
        .map_err(db)
    }

    async fn record_failure(
        &self,
        id: Uuid,
        attempts: i32,
        err: &DsarError,
        now: OffsetDateTime,
    ) -> Result<(), DsarError> {
        // `attempts` is the value before the claim incremented it.
        let tries = attempts + 1;
        let retry = tries < MAX_JOB_ATTEMPTS;
        let backoff = time::Duration::minutes(1_i64 << tries.clamp(0, 10));
        let mut msg = err.to_string();
        msg.truncate(1000);
        if retry {
            tracing::warn!(job = %id, tries, error = %msg, "dsar job failed; will retry");
        } else {
            tracing::error!(job = %id, tries, error = %msg, "dsar job failed permanently; needs a person");
        }
        sqlx::query(
            "UPDATE dsar_jobs SET status = 'failed', last_error = $2, next_attempt_at = $3 WHERE id = $1",
        )
        .bind(id)
        .bind(msg)
        .bind(retry.then_some(now + backoff))
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(())
    }

    /// Remove export archives past `expires_at` and mark the job `completed`.
    async fn expire_exports(&self, now: OffsetDateTime) -> Result<u32, DsarError> {
        let due: Vec<(Uuid, Option<String>)> = sqlx::query_as(
            "SELECT id, archive_key FROM dsar_jobs \
              WHERE kind = 'export' AND status = 'ready' AND expires_at <= $1 LIMIT 100",
        )
        .bind(now)
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        let mut n = 0;
        for (id, key) in due {
            if let Some(k) = key {
                self.blobs
                    .delete(&k)
                    .await
                    .map_err(|e| DsarError::Storage(format!("delete archive: {e}")))?;
            }
            sqlx::query(
                "UPDATE dsar_jobs SET status = 'completed', archive_key = NULL WHERE id = $1 AND status = 'ready'",
            )
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(db)?;
            n += 1;
        }
        Ok(n)
    }

    /// Publish `dsar.completed` for finished jobs whose event is outstanding; once a delete's
    /// event is out, drop the user id from every job row of that learner (the hash remains).
    pub(crate) async fn publish_pending(&self, now: OffsetDateTime) -> Result<u32, DsarError> {
        let rows: Vec<JobRow> = sqlx::query_as(&format!(
            "SELECT {JOB_COLS} FROM dsar_jobs WHERE user_id IS NOT NULL AND event_published_at IS NULL \
               AND ((kind = 'delete' AND status = 'completed') OR (kind = 'export' AND status = 'ready')) \
             ORDER BY completed_at LIMIT 100"
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(db)?;
        let mut n = 0;
        for r in rows {
            let DsarJob {
                id, user_id, kind, ..
            } = r.job;
            if let Err(e) = self.sink.completed(user_id, id, kind, now).await {
                tracing::warn!(job = %id, error = %e, "dsar.completed not delivered; will retry");
                continue;
            }
            sqlx::query("UPDATE dsar_jobs SET event_published_at = $2 WHERE id = $1")
                .bind(id)
                .bind(now)
                .execute(&self.pool)
                .await
                .map_err(db)?;
            if kind == DsarKind::Delete {
                // Erasure record: no user id left, only the salted hash.
                sqlx::query("UPDATE dsar_jobs SET user_id = NULL WHERE user_id = $1")
                    .bind(user_id)
                    .execute(&self.pool)
                    .await
                    .map_err(db)?;
            }
            n += 1;
        }
        Ok(n)
    }
}
