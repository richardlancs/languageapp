//! Idempotent upserts into `items` and `item_audio`.

use anyhow::Result;
use sqlx::PgPool;

use crate::bank::{AudioEntry, BankItem};

/// What a seed run changed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// Rows inserted.
    pub inserted: u64,
    /// Rows updated because content changed.
    pub updated: u64,
    /// Rows that already matched.
    pub unchanged: u64,
}

impl Report {
    fn add(&mut self, inserted: bool) {
        if inserted {
            self.inserted += 1;
        } else {
            self.updated += 1;
        }
    }
}

/// Upsert items on `content_id`. A row is only written when something differs, so a second run changes nothing
/// (and does not bump `updated_at`). `items.id` comes from the bank (uuid5 of the content ID) so IDs are stable
/// across databases. UK phones go to `items.phones_uk`, bank metadata (including the Phase 2 stress, connected-speech and
/// perception fields) to `items.meta`, sentence-stress word indices to `items.stress_marks`.
pub async fn upsert_items(pool: &PgPool, items: &[BankItem]) -> Result<Report> {
    let mut rep = Report::default();
    let mut tx = pool.begin().await?;
    for it in items {
        let row: Option<(bool,)> = sqlx::query_as(
            r#"
            INSERT INTO items (id, content_id, kind, text, phones, skills, primary_skill, level, l1_tags, phones_uk, meta, stress_marks)
            VALUES ($1, $2, $3, $4, $5, $6::text[]::skill_id[], NULLIF($7, '')::skill_id, $8::text::cefr_level, $9::text[]::l1_code[], $10, $11, $12)
            ON CONFLICT (content_id) DO UPDATE SET
                kind = EXCLUDED.kind, text = EXCLUDED.text, phones = EXCLUDED.phones, skills = EXCLUDED.skills,
                primary_skill = EXCLUDED.primary_skill, level = EXCLUDED.level, l1_tags = EXCLUDED.l1_tags,
                phones_uk = EXCLUDED.phones_uk, meta = EXCLUDED.meta, stress_marks = EXCLUDED.stress_marks, retired_at = NULL
            WHERE (items.kind, items.text, items.phones, items.skills::text[], items.primary_skill::text,
                   items.level::text, items.l1_tags::text[], items.phones_uk, items.meta, items.stress_marks, items.retired_at IS NULL)
                  IS DISTINCT FROM
                  (EXCLUDED.kind, EXCLUDED.text, EXCLUDED.phones, EXCLUDED.skills::text[], EXCLUDED.primary_skill::text,
                   EXCLUDED.level::text, EXCLUDED.l1_tags::text[], EXCLUDED.phones_uk, EXCLUDED.meta, EXCLUDED.stress_marks, TRUE)
            RETURNING (xmax = 0) AS inserted
            "#,
        )
        .bind(it.id)
        .bind(&it.content_id)
        .bind(&it.kind)
        .bind(&it.text)
        .bind(&it.phones.us)
        .bind(&it.skills)
        .bind(&it.primary_skill)
        .bind(&it.level)
        .bind(&it.l1_tags)
        .bind(&it.phones.uk)
        .bind(it.meta())
        .bind(it.stress_marks())
        .fetch_optional(&mut *tx)
        .await?;
        match row {
            Some((ins,)) => rep.add(ins),
            None => rep.unchanged += 1,
        }
    }
    tx.commit().await?;
    Ok(rep)
}

/// Retire (never delete) bank-managed items that are no longer in the bank. Only touches rows whose content ID is
/// not in `keep`; returns how many were newly retired.
pub async fn retire_missing(pool: &PgPool, items: &[BankItem]) -> Result<u64> {
    let keep: Vec<&str> = items.iter().map(|i| i.content_id.as_str()).collect();
    let r = sqlx::query("UPDATE items SET retired_at = now() WHERE retired_at IS NULL AND NOT (content_id = ANY($1))")
        .bind(&keep)
        .execute(pool)
        .await?;
    Ok(r.rows_affected())
}

/// Upsert reference audio on `(item, accent, voice)`. `qa_status` is left at its default (`pending`) for new
/// rows and never changed for existing ones, so a listener's approval survives a reseed.
pub async fn upsert_audio(pool: &PgPool, entries: &[AudioEntry]) -> Result<Report> {
    let mut rep = Report::default();
    let mut tx = pool.begin().await?;
    for e in entries {
        let row: Option<(bool,)> = sqlx::query_as(
            r#"
            INSERT INTO item_audio (item_id, accent, voice, storage_key, mime_type, duration_ms, sample_rate_hz, source)
            SELECT i.id, $2::text::accent, $3, $4, $5, $6, $7, $8 FROM items i WHERE i.content_id = $1
            ON CONFLICT (item_id, accent, voice) DO UPDATE SET
                storage_key = EXCLUDED.storage_key, mime_type = EXCLUDED.mime_type, duration_ms = EXCLUDED.duration_ms,
                sample_rate_hz = EXCLUDED.sample_rate_hz, source = EXCLUDED.source
            WHERE (item_audio.storage_key, item_audio.mime_type, item_audio.duration_ms, item_audio.sample_rate_hz, item_audio.source)
                  IS DISTINCT FROM
                  (EXCLUDED.storage_key, EXCLUDED.mime_type, EXCLUDED.duration_ms, EXCLUDED.sample_rate_hz, EXCLUDED.source)
            RETURNING (xmax = 0) AS inserted
            "#,
        )
        .bind(&e.content_id)
        .bind(&e.accent)
        .bind(&e.voice)
        .bind(&e.storage_key)
        .bind(&e.mime_type)
        .bind(e.duration_ms)
        .bind(e.sample_rate_hz)
        .bind(&e.source)
        .fetch_optional(&mut *tx)
        .await?;
        match row {
            Some((ins,)) => rep.add(ins),
            None => rep.unchanged += 1,
        }
    }
    tx.commit().await?;
    Ok(rep)
}

/// Delete `item_audio` rows for bank items whose `(content_id, accent, voice)` is not in the manifest (for example
/// after swapping the placeholder voice for Kokoro). Returns the number of rows removed.
pub async fn prune_audio(pool: &PgPool, entries: &[AudioEntry]) -> Result<u64> {
    let keys: Vec<String> = entries
        .iter()
        .map(|e| format!("{}|{}|{}", e.content_id, e.accent, e.voice))
        .collect();
    let r = sqlx::query(
        "DELETE FROM item_audio a USING items i WHERE a.item_id = i.id AND NOT ((i.content_id || '|' || a.accent || '|' || a.voice) = ANY($1))",
    )
    .bind(&keys)
    .execute(pool)
    .await?;
    Ok(r.rows_affected())
}
