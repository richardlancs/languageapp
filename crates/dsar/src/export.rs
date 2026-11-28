//! Export worker: every row and recording about one learner, zipped.
//!
//! Archive layout: `manifest.json`, `data/<table>.json` (one JSON array per table,
//! credentials removed), `audio/<attempt_id>.wav` (normalised) and
//! `audio/<attempt_id>.original`. Stored at `dsar/<user_id>/<job_id>.zip` in the audio bucket.

use bytes::Bytes;
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::repo::{JobRow, db};
use crate::schema::{Ids, Schema};
use crate::zipw::ZipWriter;
use crate::{DsarError, DsarService, EXPORT_FORMAT_VERSION, EXPORT_TABLES, ExportManifest};

/// Keys never written to an export (credentials and internal pointers).
pub(crate) fn is_secret_key(k: &str) -> bool {
    matches!(
        k,
        "password_hash" | "token_hash" | "csrf_hash" | "archive_key"
    ) || k.contains("password")
        || k.ends_with("_secret")
        || k.ends_with("_token")
}

/// Object keys behind a stored `audio_key`: a prefix (ends with `/`) holds `original` and
/// `normalised.wav`; anything else is a single object.
pub(crate) fn audio_objects(key: &str) -> Vec<(String, &'static str)> {
    if key.ends_with('/') {
        vec![
            (format!("{key}normalised.wav"), ".wav"),
            (format!("{key}original"), ".original"),
        ]
    } else {
        vec![(key.to_string(), ".bin")]
    }
}

pub(crate) fn archive_key(user: Uuid, job: Uuid) -> String {
    format!("dsar/{user}/{job}.zip")
}

impl DsarService {
    pub(crate) async fn run_export(
        &self,
        row: &JobRow,
        now: OffsetDateTime,
    ) -> Result<(), DsarError> {
        let user = row.job.user_id;
        let job_id = row.job.id;

        // One consistent snapshot for every table.
        let mut tx = self.pool.begin().await.map_err(db)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let schema = Schema::load(&mut tx).await?;
        let ids = Ids::load(&mut tx, &schema, user).await?;

        let mut zip = ZipWriter::new();
        let mut counts = Vec::new();
        let mut absent = Vec::new();
        let mut redacted = std::collections::BTreeSet::new();
        let mut audio_files = Vec::new();

        for &table in EXPORT_TABLES {
            if !schema.has_table(table) {
                absent.push(table.to_string());
                continue;
            }
            let Some(scope) = schema.scope(table) else {
                return Err(DsarError::Storage(format!(
                    "table {table} has no user, attempt or conversation column"
                )));
            };
            let sql = format!(
                "SELECT to_jsonb(t) FROM {table} t WHERE {} ORDER BY to_jsonb(t)::text",
                scope.predicate()
            );
            let mut rows: Vec<Value> = sqlx::query_scalar(&sql)
                .bind(user)
                .bind(&ids.attempts)
                .bind(&ids.conversations)
                .fetch_all(&mut *tx)
                .await
                .map_err(db)?;
            for r in &mut rows {
                if let Value::Object(m) = r {
                    m.retain(|k, _| {
                        let secret = is_secret_key(k);
                        if secret {
                            redacted.insert(k.clone());
                        }
                        !secret
                    });
                }
            }
            if schema.has_column(table, "audio_key") {
                self.add_audio(&mut zip, table, &rows, &mut audio_files)
                    .await?;
            }
            let body = serde_json::to_vec_pretty(&rows)
                .map_err(|e| DsarError::Storage(format!("json: {e}")))?;
            zip.add(&format!("data/{table}.json"), &body)?;
            counts.push((table.to_string(), rows.len() as u64));
        }
        tx.rollback().await.map_err(db)?;

        let manifest = ExportManifest {
            job_id,
            user_id: user,
            generated_at: now,
            format_version: EXPORT_FORMAT_VERSION,
            tables: counts,
            audio_files,
            absent_tables: absent,
            redacted_columns: redacted.into_iter().collect(),
        };
        zip.add(
            "manifest.json",
            &serde_json::to_vec_pretty(&manifest)
                .map_err(|e| DsarError::Storage(format!("json: {e}")))?,
        )?;
        let archive = zip.finish()?;
        let size = archive.len() as i64;
        let key = archive_key(user, job_id);
        self.blobs
            .put(&key, Bytes::from(archive), "application/zip")
            .await
            .map_err(|e| DsarError::Storage(format!("put archive: {e}")))?;

        let expires = now + time::Duration::hours(i64::from(self.cfg.link_ttl_hours));
        let manifest_json = serde_json::to_value(&manifest)
            .map_err(|e| DsarError::Storage(format!("json: {e}")))?;
        sqlx::query(
            "UPDATE dsar_jobs SET status = 'ready', completed_at = $2, expires_at = $3, \
             size_bytes = $4, archive_key = $5, manifest = $6, last_error = NULL \
             WHERE id = $1 AND status = 'running'",
        )
        .bind(job_id)
        .bind(now)
        .bind(expires)
        .bind(size)
        .bind(&key)
        .bind(manifest_json)
        .execute(&self.pool)
        .await
        .map_err(db)?;
        Ok(())
    }

    /// Fetch the recordings referenced by `rows[].audio_key` into the archive.
    async fn add_audio(
        &self,
        zip: &mut ZipWriter,
        table: &str,
        rows: &[Value],
        names: &mut Vec<String>,
    ) -> Result<(), DsarError> {
        for (i, r) in rows.iter().enumerate() {
            let Some(key) = r.get("audio_key").and_then(Value::as_str) else {
                continue;
            };
            if r.get("audio_deleted_at").is_some_and(|v| !v.is_null()) {
                continue; // retention already removed the objects
            }
            let id = r
                .get("id")
                .and_then(Value::as_str)
                .map_or_else(|| i.to_string(), str::to_string);
            for (obj, ext) in audio_objects(key) {
                match self.blobs.get(&obj).await {
                    Ok(bytes) => {
                        let name = if table == "attempts" {
                            format!("audio/{id}{ext}")
                        } else {
                            format!("audio/{table}/{id}{ext}")
                        };
                        zip.add(&name, &bytes)?;
                        names.push(name);
                    }
                    Err(clearspeak_blobstore::BlobError::NotFound(_)) => {}
                    Err(e) => return Err(DsarError::Storage(format!("get audio: {e}"))),
                }
            }
        }
        Ok(())
    }
}
