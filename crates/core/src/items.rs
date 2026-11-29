//! `GET /v1/items` and `GET /v1/items/{id}`.

use std::collections::HashMap;
use std::str::FromStr;

use clearspeak_domain::{Phoneme, SkillId};
use clearspeak_store::repo;
use clearspeak_store::repo::items::{ItemAudioRow, ItemFilter, ItemRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::security::{b64url, b64url_decode};
use crate::validate;
use crate::views::{ItemMeta, ItemPage, ItemView, ItemWord, ReferenceAudioView};

/// Query parameters of `GET /v1/items` (raw strings from the URL).
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct ItemQuery {
    /// Skill ID.
    pub skill: Option<String>,
    /// Item kind.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// CEFR level.
    pub level: Option<String>,
    /// L1 tag.
    pub l1: Option<String>,
    /// ARPAbet phone without stress digit.
    pub phoneme: Option<String>,
    /// Page size (1 to 100, default 20).
    pub limit: Option<String>,
    /// Opaque cursor.
    pub cursor: Option<String>,
}

fn bad(param: &str) -> CoreError {
    CoreError::with_detail(
        ErrorCode::BadRequest,
        format!("Invalid query parameter `{param}`."),
    )
}

impl Core {
    /// List items.
    pub async fn list_items(&self, q: ItemQuery) -> CoreResult<ItemPage> {
        let mut f = ItemFilter::default();
        if let Some(s) = q.skill {
            f.skill = Some(SkillId::from_str(&s).map_err(|_| bad("skill"))?.to_string());
        }
        if let Some(k) = q.kind {
            if !validate::is_item_kind(&k) {
                return Err(bad("type"));
            }
            f.kind = Some(k);
        }
        if let Some(l) = q.level {
            if !validate::is_cefr(&l) {
                return Err(bad("level"));
            }
            f.level = Some(l);
        }
        if let Some(l1) = q.l1 {
            if !validate::is_l1(&l1) {
                return Err(bad("l1"));
            }
            f.l1 = Some(l1);
        }
        if let Some(p) = q.phoneme {
            f.phoneme = Some(
                Phoneme::from_str(&p)
                    .map_err(|_| bad("phoneme"))?
                    .to_string(),
            );
        }
        let limit: i64 = match q.limit {
            None => 20,
            Some(s) => s
                .parse()
                .ok()
                .filter(|n| (1..=100).contains(n))
                .ok_or_else(|| bad("limit"))?,
        };
        if let Some(c) = q.cursor {
            let raw = (!c.is_empty() && c.len() <= 512)
                .then(|| b64url_decode(&c))
                .flatten()
                .ok_or_else(|| bad("cursor"))?;
            f.after_content_id = Some(String::from_utf8(raw).map_err(|_| bad("cursor"))?);
        }
        let mut rows = repo::items::list(&self.pool, &f, limit + 1).await?;
        let next_cursor = if rows.len() as i64 > limit {
            rows.truncate(limit as usize);
            rows.last().map(|r| b64url(r.content_id.as_bytes()))
        } else {
            None
        };
        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        let audio = repo::items::audio_for(&self.pool, &ids).await?;
        let items = self.render_items(rows, audio).await?;
        Ok(ItemPage { items, next_cursor })
    }

    /// One item with presigned reference audio.
    pub async fn get_item(&self, id: Uuid) -> CoreResult<ItemView> {
        // The item and its audio rows are keyed by the same ID: fetch them together.
        let (row, audio) = tokio::try_join!(repo::items::get(&self.pool, id), async {
            repo::items::audio_for(&self.pool, &[id]).await
        })?;
        let row = row.ok_or_else(|| CoreError::new(ErrorCode::NotFound))?;
        Ok(self.render_items(vec![row], audio).await?.remove(0))
    }

    async fn render_items(
        &self,
        rows: Vec<ItemRow>,
        audio_rows: Vec<ItemAudioRow>,
    ) -> CoreResult<Vec<ItemView>> {
        let mut audio: HashMap<Uuid, Vec<ItemAudioRow>> = HashMap::new();
        for a in audio_rows {
            audio.entry(a.item_id).or_default().push(a);
        }
        let ttl = self.cfg.reference_url_ttl;
        let expires_at = OffsetDateTime::now_utc() + ttl;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let mut refs = Vec::new();
            for a in audio.remove(&r.id).unwrap_or_default() {
                let url = self
                    .reference_blobs
                    .presign_get(&a.storage_key, ttl)
                    .await
                    .map_err(CoreError::internal)?;
                refs.push(ReferenceAudioView {
                    accent: a.accent,
                    voice: a.voice,
                    url,
                    mime_type: a.mime_type,
                    duration_ms: u32::try_from(a.duration_ms).unwrap_or(1).max(1),
                    expires_at,
                });
            }
            out.push(item_view(r, refs));
        }
        Ok(out)
    }
}

/// The API shape of an item row with the given reference audio.
pub(crate) fn item_view(r: ItemRow, reference_audio: Vec<ReferenceAudioView>) -> ItemView {
    ItemView {
        id: r.id,
        content_id: r.content_id,
        kind: r.kind,
        text: r.text,
        phones: r.phones,
        skills: r.skills,
        primary_skill: r.primary_skill,
        level: r.level,
        l1_tags: r.l1_tags,
        meta: ItemMeta::from_db(&r.meta),
        words: ItemWord::list_from_db(&r.meta),
        phones_uk: r.phones_uk,
        reference_audio,
    }
}
