//! `items` and `item_audio` (read side; the seed loader writes them).

use sqlx::{PgExecutor, QueryBuilder};
use uuid::Uuid;

use crate::StoreResult;

/// An `items` row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ItemRow {
    /// ID.
    pub id: Uuid,
    /// Content-bank ID.
    pub content_id: String,
    /// Kind.
    pub kind: String,
    /// Text.
    pub text: String,
    /// ARPAbet with stress digits.
    pub phones: String,
    /// Skill IDs.
    pub skills: Vec<String>,
    /// Primary skill.
    pub primary_skill: Option<String>,
    /// CEFR level.
    pub level: String,
    /// L1 tags.
    pub l1_tags: Vec<String>,
    /// RP transcription (empty when unknown).
    pub phones_uk: String,
    /// Content-bank metadata (`target_phonemes`, `contrast`, `uk_needs_review`, `words`).
    pub meta: serde_json::Value,
}

/// An `item_audio` row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ItemAudioRow {
    /// Item.
    pub item_id: Uuid,
    /// Accent.
    pub accent: String,
    /// Voice.
    pub voice: String,
    /// Object-storage key.
    pub storage_key: String,
    /// MIME type.
    pub mime_type: String,
    /// Duration.
    pub duration_ms: i32,
}

/// IDs of active items that have at least one reference recording (`item_audio`).
pub async fn ids_with_audio(ex: impl PgExecutor<'_>) -> StoreResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT i.id FROM items i
         WHERE i.retired_at IS NULL AND EXISTS (SELECT 1 FROM item_audio a WHERE a.item_id = i.id)",
    )
    .fetch_all(ex)
    .await?)
}

/// Filters for [`list`]. All combine with AND. Values must be validated by the caller.
#[derive(Debug, Clone, Default)]
pub struct ItemFilter {
    /// Skill ID the item exercises.
    pub skill: Option<String>,
    /// Item kind.
    pub kind: Option<String>,
    /// CEFR level.
    pub level: Option<String>,
    /// L1 tag.
    pub l1: Option<String>,
    /// ARPAbet phone (no stress): matches `phone:P`, `phone:P@ctx` and contrasts involving P.
    pub phoneme: Option<String>,
    /// Only items with `content_id` greater than this (keyset cursor).
    pub after_content_id: Option<String>,
}

const COLS: &str = "id, content_id, kind, text, phones, skills::text[] AS skills, \
     primary_skill::text AS primary_skill, level::text AS level, l1_tags::text[] AS l1_tags, phones_uk, meta";

/// Non-retired items matching `f`, ordered by `content_id`, at most `limit`.
pub async fn list(
    ex: impl PgExecutor<'_>,
    f: &ItemFilter,
    limit: i64,
) -> StoreResult<Vec<ItemRow>> {
    let mut q = QueryBuilder::new(format!("SELECT {COLS} FROM items WHERE retired_at IS NULL"));
    if let Some(s) = &f.skill {
        q.push(" AND ")
            .push_bind(s.clone())
            .push("::text = ANY (skills::text[])");
    }
    if let Some(k) = &f.kind {
        q.push(" AND kind = ").push_bind(k.clone());
    }
    if let Some(l) = &f.level {
        q.push(" AND level::text = ").push_bind(l.clone());
    }
    if let Some(l1) = &f.l1 {
        q.push(" AND ")
            .push_bind(l1.clone())
            .push("::text = ANY (l1_tags::text[])");
    }
    if let Some(p) = &f.phoneme {
        q.push(" AND EXISTS (SELECT 1 FROM unnest(skills::text[]) s WHERE s = 'phone:' || ")
            .push_bind(p.clone())
            .push(" OR s LIKE 'phone:' || ")
            .push_bind(p.clone())
            .push(" || '@%' OR s LIKE 'contrast:' || ")
            .push_bind(p.clone())
            .push(" || '-%' OR s LIKE 'contrast:%-' || ")
            .push_bind(p.clone())
            .push(")");
    }
    if let Some(c) = &f.after_content_id {
        q.push(" AND content_id > ").push_bind(c.clone());
    }
    q.push(" ORDER BY content_id LIMIT ").push_bind(limit);
    Ok(q.build_query_as().fetch_all(ex).await?)
}

/// One item by ID (retired items included: old attempts still reference them).
pub async fn get(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<Option<ItemRow>> {
    let sql = format!("SELECT {COLS} FROM items WHERE id = $1");
    Ok(sqlx::query_as(&sql).bind(id).fetch_optional(ex).await?)
}

/// Whether an item exists and is not retired.
pub async fn is_active(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<bool> {
    let row: Option<(i32,)> =
        sqlx::query_as("SELECT 1 FROM items WHERE id = $1 AND retired_at IS NULL")
            .bind(id)
            .fetch_optional(ex)
            .await?;
    Ok(row.is_some())
}

/// Reference audio (not QA-rejected) for these items.
pub async fn audio_for(
    ex: impl PgExecutor<'_>,
    item_ids: &[Uuid],
) -> StoreResult<Vec<ItemAudioRow>> {
    Ok(sqlx::query_as(
        "SELECT item_id, accent::text AS accent, voice, storage_key, mime_type, duration_ms
         FROM item_audio WHERE item_id = ANY ($1) AND qa_status <> 'rejected'
         ORDER BY item_id, accent, voice",
    )
    .bind(item_ids)
    .fetch_all(ex)
    .await?)
}

/// Every non-retired item, ordered by `content_id` (the engine's item bank).
pub async fn list_active(ex: impl PgExecutor<'_>) -> StoreResult<Vec<ItemRow>> {
    let sql = format!("SELECT {COLS} FROM items WHERE retired_at IS NULL ORDER BY content_id");
    Ok(sqlx::query_as(&sql).fetch_all(ex).await?)
}

/// Non-retired items that exercise `skill`, items tagged for `l1` first, then by `content_id`.
pub async fn for_skill(
    ex: impl PgExecutor<'_>,
    skill: &str,
    l1: &str,
    limit: i64,
) -> StoreResult<Vec<ItemRow>> {
    let sql = format!(
        "SELECT {COLS} FROM items WHERE retired_at IS NULL AND $1::text = ANY (skills::text[])
         ORDER BY ($2::text = ANY (l1_tags::text[])) DESC, content_id LIMIT $3"
    );
    Ok(sqlx::query_as(&sql)
        .bind(skill)
        .bind(l1)
        .bind(limit)
        .fetch_all(ex)
        .await?)
}

/// The fixed fallback set for drill packs: easiest levels first, items tagged for `l1` first,
/// then by `content_id`, so the same bank always yields the same order.
pub async fn fallback(ex: impl PgExecutor<'_>, l1: &str, limit: i64) -> StoreResult<Vec<ItemRow>> {
    let sql = format!(
        "SELECT {COLS} FROM items WHERE retired_at IS NULL
         ORDER BY level::text, ($1::text = ANY (l1_tags::text[])) DESC, content_id LIMIT $2"
    );
    Ok(sqlx::query_as(&sql)
        .bind(l1)
        .bind(limit)
        .fetch_all(ex)
        .await?)
}
