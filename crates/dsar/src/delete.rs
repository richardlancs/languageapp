//! Delete worker: audio objects, then every row in one transaction, then proof.
//!
//! Order of work (all steps idempotent, so a crash at any point is repaired by a retry):
//! 1. keep pseudonymised consent evidence on the job row;
//! 2. delete every audio object (and earlier export archives), then `head` each one;
//! 3. purge the training corpus (injected [`CorpusPurger`]);
//! 4. one transaction: delete rows in [`DELETE_ORDER`], scrub payload tables, run the
//!    verification query over the *live* schema (every table with a user, attempt or
//!    conversation column, not just our lists) and roll back if anything is left;
//! 5. the job becomes `completed` with the verification stored; `dsar.completed` is
//!    published by [`DsarService::publish_pending`], which then removes the user id.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::export::audio_objects;
use crate::repo::{JobRow, db};
use crate::schema::{Ids, Schema, Scope};
use crate::{ANONYMISE_TABLES, DELETE_ORDER, DsarError, DsarService, PAYLOAD_TABLES};

/// Result of the "nothing is left" query. Stored on the job (no personal data).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErasureReport {
    /// Rows still present per table (only non-zero entries).
    pub rows_left: BTreeMap<String, u64>,
    /// Tables checked.
    pub tables_checked: u64,
    /// Audio and archive objects checked with `head`.
    pub objects_checked: u64,
    /// Objects that still exist.
    pub objects_left: Vec<String>,
    /// Training-corpus items purged.
    pub corpus_items_purged: u64,
}

impl ErasureReport {
    /// True when nothing remains.
    pub fn is_clean(&self) -> bool {
        self.rows_left.is_empty() && self.objects_left.is_empty()
    }
}

/// Count rows still tied to the learner in every table of the live schema. `ids` are the
/// attempt and conversation ids captured before deletion.
pub(crate) async fn rows_left(
    conn: &mut PgConnection,
    schema: &Schema,
    user: Uuid,
    ids: &Ids,
    skip: &[&str],
) -> Result<(BTreeMap<String, u64>, u64), DsarError> {
    let mut tables: Vec<String> = vec!["users".into()];
    for col in ["user_id", "attempt_id", "conversation_id"] {
        tables.extend(schema.tables_with(col));
    }
    tables.sort();
    tables.dedup();
    let mut left = BTreeMap::new();
    let mut checked = 0;
    for t in tables {
        if skip.contains(&t.as_str()) {
            continue;
        }
        let Some(scope) = schema.scope(&t) else {
            continue;
        };
        // A table that has user_id is scoped by it even if it also has attempt_id.
        debug_assert!(!matches!(scope, Scope::UserId) || t == "users");
        let sql = format!("SELECT count(*) FROM {t} WHERE {}", scope.predicate());
        let n: i64 = sqlx::query_scalar(&sql)
            .bind(user)
            .bind(&ids.attempts)
            .bind(&ids.conversations)
            .fetch_one(&mut *conn)
            .await
            .map_err(db)?;
        checked += 1;
        if n > 0 {
            left.insert(t, n as u64);
        }
    }
    for t in PAYLOAD_TABLES {
        if schema.has_table(t) {
            let n: i64 = sqlx::query_scalar(&format!(
                "SELECT count(*) FROM {t} WHERE payload ->> 'user_id' = $1::text"
            ))
            .bind(user)
            .fetch_one(&mut *conn)
            .await
            .map_err(db)?;
            checked += 1;
            if n > 0 {
                left.insert((*t).to_string(), n as u64);
            }
        }
    }
    Ok((left, checked))
}

impl DsarService {
    /// The verification query on its own: rows left for `user` in the live schema.
    /// After a completed deletion every count is zero (attempt and conversation children
    /// can no longer be reached by id, so this checks user-keyed tables and `users`).
    pub async fn verify_user_erased(&self, user: Uuid) -> Result<ErasureReport, DsarError> {
        let mut conn = self.pool.acquire().await.map_err(db)?;
        let schema = Schema::load(&mut conn).await?;
        let ids = Ids::load(&mut conn, &schema, user).await?;
        let (left, checked) = rows_left(&mut conn, &schema, user, &ids, &["dsar_jobs"]).await?;
        Ok(ErasureReport {
            rows_left: left,
            tables_checked: checked,
            ..ErasureReport::default()
        })
    }

    pub(crate) async fn run_delete(
        &self,
        row: &JobRow,
        now: OffsetDateTime,
    ) -> Result<(), DsarError> {
        let user = row.job.user_id;
        let job_id = row.job.id;

        let mut conn = self.pool.acquire().await.map_err(db)?;
        let schema = Schema::load(&mut conn).await?;
        let ids = Ids::load(&mut conn, &schema, user).await?;

        // 1. Consent evidence, pseudonymised (no user id, no email): kept only on the job row.
        if schema.has_table("consents") && !row.consent_evidence_set {
            let evidence: Vec<Value> = sqlx::query_scalar(
                "SELECT jsonb_build_object('consent_type', consent_type, \
                        'policy_version', policy_version, 'granted_at', granted_at, \
                        'revoked_at', revoked_at, 'source', source) \
                   FROM consents WHERE user_id = $1 ORDER BY granted_at",
            )
            .bind(user)
            .fetch_all(&mut *conn)
            .await
            .map_err(db)?;
            if !evidence.is_empty() {
                sqlx::query("UPDATE dsar_jobs SET consent_evidence = $2 WHERE id = $1")
                    .bind(job_id)
                    .bind(Value::Array(evidence))
                    .execute(&mut *conn)
                    .await
                    .map_err(db)?;
            }
        }

        // 2. Objects: every audio prefix and every export archive of this learner.
        let mut keys: Vec<String> = Vec::new();
        for table in schema.tables_with("audio_key") {
            if !schema.has_column(&table, "user_id") && table != "attempts" {
                continue;
            }
            let scope = schema.scope(&table).unwrap_or(Scope::UserColumn);
            let found: Vec<String> = sqlx::query_scalar(&format!(
                "SELECT audio_key FROM {table} WHERE audio_key IS NOT NULL AND {}",
                scope.predicate()
            ))
            .bind(user)
            .bind(&ids.attempts)
            .bind(&ids.conversations)
            .fetch_all(&mut *conn)
            .await
            .map_err(db)?;
            for k in found {
                keys.extend(audio_objects(&k).into_iter().map(|(o, _)| o));
            }
        }
        let archives: Vec<String> = sqlx::query_scalar(
            "SELECT archive_key FROM dsar_jobs WHERE user_id = $1 AND archive_key IS NOT NULL",
        )
        .bind(user)
        .fetch_all(&mut *conn)
        .await
        .map_err(db)?;
        keys.extend(archives);
        keys.sort();
        keys.dedup();

        let mut report = ErasureReport::default();
        for k in &keys {
            self.blobs
                .delete(k)
                .await
                .map_err(|e| DsarError::Storage(format!("delete object: {e}")))?;
        }
        for k in &keys {
            report.objects_checked += 1;
            match self.blobs.head(k).await {
                Ok(None) => {}
                Ok(Some(_)) => report.objects_left.push(k.clone()),
                Err(e) => return Err(DsarError::Storage(format!("head object: {e}"))),
            }
        }
        if !report.objects_left.is_empty() {
            return Err(DsarError::Storage(format!(
                "{} objects survived deletion",
                report.objects_left.len()
            )));
        }

        // 3a. Payment provider (before the local customer mapping disappears).
        let customers: Vec<String> = if schema.has_table("billing_customers") {
            sqlx::query_scalar(
                "SELECT provider_customer_id FROM billing_customers WHERE user_id = $1",
            )
            .bind(user)
            .fetch_all(&mut *conn)
            .await
            .map_err(db)?
        } else {
            Vec::new()
        };
        self.eraser.erase(user, &customers).await?;

        // 3b. Training corpus.
        report.corpus_items_purged = self.purger.purge_user(user).await?;

        // 4. Rows, in one transaction, with the verification inside it.
        let mut tx = self.pool.begin().await.map_err(db)?;
        // Serialise with writers that still hold the account (FOR UPDATE on the user row).
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
            .bind(user)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
        for &table in DELETE_ORDER {
            if !schema.has_table(table) {
                continue;
            }
            let Some(scope) = schema.scope(table) else {
                return Err(DsarError::Storage(format!("cannot scope table {table}")));
            };
            sqlx::query(&format!("DELETE FROM {table} WHERE {}", scope.predicate()))
                .bind(user)
                .bind(&ids.attempts)
                .bind(&ids.conversations)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
        }
        for t in ANONYMISE_TABLES {
            if schema.has_column(t, "user_id") {
                sqlx::query(&format!("UPDATE {t} SET user_id = NULL WHERE user_id = $1"))
                    .bind(user)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
            }
        }
        for t in PAYLOAD_TABLES {
            if schema.has_table(t) {
                sqlx::query(&format!(
                    "DELETE FROM {t} WHERE payload ->> 'user_id' = $1::text"
                ))
                .bind(user)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            }
        }
        // Earlier exports of this learner are gone (objects deleted above).
        sqlx::query(
            "UPDATE dsar_jobs SET archive_key = NULL, \
                    status = CASE WHEN status = 'ready' THEN 'completed' ELSE status END \
              WHERE user_id = $1 AND kind = 'export'",
        )
        .bind(user)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE dsar_jobs SET status = 'cancelled', completed_at = $2 \
              WHERE user_id = $1 AND kind = 'export' AND status IN ('queued', 'running', 'failed')",
        )
        .bind(user)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db)?;

        let (left, checked) = rows_left(&mut tx, &schema, user, &ids, &["dsar_jobs"]).await?;
        report.rows_left = left;
        report.tables_checked = checked;
        if !report.is_clean() {
            // Dropping the transaction rolls everything back; the job retries.
            return Err(DsarError::Storage(format!(
                "verification failed: rows left in {:?}",
                report.rows_left.keys().collect::<Vec<_>>()
            )));
        }
        let verification =
            serde_json::to_value(&report).map_err(|e| DsarError::Storage(format!("json: {e}")))?;
        sqlx::query(
            "UPDATE dsar_jobs SET status = 'completed', completed_at = $2, verification = $3, \
                    last_error = NULL WHERE id = $1",
        )
        .bind(job_id)
        .bind(now)
        .bind(verification)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(())
    }
}
