//! Offline drill packs (Phase 4, interface 1): `GET /v1/drill-packs`.
//!
//! A pack is a manifest of items plus reference-audio digests. It is built from the learner's
//! due and focus skills plus a fixed fallback set, then stored once per `(pack_id, version)`:
//! `pack_id` is stable per `(user, l1, accent, size)` and `version` is a digest of the item
//! IDs and audio digests, so a stored pack never changes and clients refresh when `version`
//! does. Presigned audio URLs are added per request.

use std::collections::HashSet;
use std::time::Duration;

use clearspeak_store::repo;
use clearspeak_store::repo::items::{ItemAudioRow, ItemRow};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::items::item_view;
use crate::security::sha256;
use crate::validate;
use crate::views::ItemView;

/// Smallest and largest pack, and the default.
pub const MIN_SIZE: usize = 5;
/// Largest pack.
pub const MAX_SIZE: usize = 50;
/// Default pack size.
pub const DEFAULT_SIZE: usize = 20;

/// Query of `GET /v1/drill-packs` (raw strings from the URL).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DrillPackQuery {
    /// L1 (default: the learner's).
    pub l1: Option<String>,
    /// `us` or `uk` (default: the learner's target accent).
    pub accent: Option<String>,
    /// Items in the pack (5 to 50, default 20).
    pub size: Option<String>,
}

/// One reference-audio file of a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackAudio {
    /// Item.
    pub item_id: Uuid,
    /// Accent.
    pub accent: String,
    /// Presigned GET URL.
    pub url: String,
    /// Lower-case hex SHA-256 of the file.
    pub sha256: String,
    /// Size of the file.
    pub bytes: u64,
}

/// `DrillPack`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrillPackView {
    /// Stable per `(user, l1, accent, size)`.
    pub pack_id: Uuid,
    /// Digest of the contents; immutable per `(pack_id, version)`.
    pub version: String,
    /// When this version was first built.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// The items (without `reference_audio`: see `audio`).
    pub items: Vec<ItemView>,
    /// Reference audio for the pack's accent.
    pub audio: Vec<PackAudio>,
    /// When the audio URLs stop working (the items stay valid).
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// What is stored per `(pack_id, version)`: no URLs.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredPack {
    items: Vec<ItemView>,
    audio: Vec<StoredAudio>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredAudio {
    item_id: Uuid,
    accent: String,
    storage_key: String,
    sha256: String,
    bytes: u64,
}

fn bad(param: &str) -> CoreError {
    CoreError::with_detail(
        ErrorCode::BadRequest,
        format!("Invalid query parameter `{param}`."),
    )
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// A UUID derived from a digest, so the same inputs give the same ID.
fn uuid_from(digest: &[u8; 32]) -> Uuid {
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    uuid::Builder::from_random_bytes(b).into_uuid()
}

/// Pick `size` items: the learner's skills in priority order (about three quarters of the
/// pack), then the fixed fallback set.
fn choose(by_skill: Vec<Vec<ItemRow>>, fallback: Vec<ItemRow>, size: usize) -> Vec<ItemRow> {
    let skill_cap = (size * 3).div_ceil(4);
    let mut seen: HashSet<Uuid> = HashSet::new();
    let mut out: Vec<ItemRow> = Vec::with_capacity(size);
    // Round-robin over the skills so one skill cannot fill the pack.
    let mut cursors: Vec<std::vec::IntoIter<ItemRow>> =
        by_skill.into_iter().map(Vec::into_iter).collect();
    'rr: loop {
        let mut any = false;
        for c in &mut cursors {
            for r in c.by_ref() {
                if seen.insert(r.id) {
                    out.push(r);
                    any = true;
                    break;
                }
            }
            if out.len() >= skill_cap {
                break 'rr;
            }
        }
        if !any {
            break;
        }
    }
    for r in fallback {
        if out.len() >= size {
            break;
        }
        if seen.insert(r.id) {
            out.push(r);
        }
    }
    out
}

impl Core {
    /// `GET /v1/drill-packs`.
    pub async fn drill_pack(&self, user_id: Uuid, q: DrillPackQuery) -> CoreResult<DrillPackView> {
        let profile = repo::users::get_profile(&self.pool, user_id)
            .await?
            .ok_or_else(|| {
                CoreError::with_detail(ErrorCode::InvalidState, "Finish your profile first.")
            })?;
        let l1 = match q.l1 {
            Some(l) if validate::is_l1(&l) => l,
            Some(_) => return Err(bad("l1")),
            None => profile.l1.clone().ok_or_else(|| {
                CoreError::with_detail(ErrorCode::InvalidState, "Finish your profile first.")
            })?,
        };
        let accent = match q.accent {
            Some(a) if validate::is_accent(&a) => a,
            Some(_) => return Err(bad("accent")),
            None => profile.target_accent.clone(),
        };
        let size = match q.size {
            None => DEFAULT_SIZE,
            Some(s) => s
                .parse::<usize>()
                .ok()
                .filter(|n| (MIN_SIZE..=MAX_SIZE).contains(n))
                .ok_or_else(|| bad("size"))?,
        };

        let now = OffsetDateTime::now_utc();
        let state = self.learner_state(user_id).await?;
        let mut skills: Vec<String> = Vec::new();
        for s in self
            .engine
            .due_skills(&state, now)
            .into_iter()
            .chain(self.engine.focus_skills(&state, 5))
        {
            let s = s.to_string();
            if !skills.contains(&s) {
                skills.push(s);
            }
        }
        skills.truncate(12);
        let per_skill = i64::try_from(size).unwrap_or(20);
        let mut by_skill = Vec::with_capacity(skills.len());
        for s in &skills {
            by_skill.push(repo::items::for_skill(&self.pool, s, &l1, per_skill).await?);
        }
        let fallback = repo::items::fallback(&self.pool, &l1, per_skill * 2).await?;
        let mut rows = choose(by_skill, fallback, size);
        if rows.is_empty() {
            return Err(CoreError::with_detail(
                ErrorCode::NotFound,
                "No items are available for a drill pack.",
            ));
        }
        rows.sort_by(|a, b| a.content_id.cmp(&b.content_id));

        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        let mut audio_rows: Vec<ItemAudioRow> = repo::items::audio_for(&self.pool, &ids)
            .await?
            .into_iter()
            .filter(|a| a.accent == accent)
            .collect();
        // One file per item: the first voice (the query orders by voice).
        let mut have: HashSet<Uuid> = HashSet::new();
        audio_rows.retain(|a| have.insert(a.item_id));
        let mut audio = Vec::with_capacity(audio_rows.len());
        for a in audio_rows {
            let (sha, bytes) = self.audio_digest(&a.storage_key).await?;
            audio.push(StoredAudio {
                item_id: a.item_id,
                accent: a.accent,
                storage_key: a.storage_key,
                sha256: sha,
                bytes,
            });
        }

        let mut ident = format!("pack|{user_id}|{l1}|{accent}|{size}");
        let pack_id = uuid_from(&sha256(ident.as_bytes()));
        ident.clear();
        for r in &rows {
            ident.push_str(&r.id.to_string());
            ident.push(';');
        }
        for a in &audio {
            ident.push_str(&format!("{}:{}:{};", a.item_id, a.sha256, a.accent));
        }
        let version = hex(&sha256(ident.as_bytes())[..8]);

        let stored = StoredPack {
            items: rows.into_iter().map(|r| item_view(r, Vec::new())).collect(),
            audio,
        };
        let manifest = serde_json::to_value(&stored).map_err(CoreError::internal)?;
        let (manifest, created_at) =
            repo::mobile::pack_put(&self.pool, pack_id, &version, user_id, &manifest).await?;
        let stored: StoredPack = serde_json::from_value(manifest).map_err(CoreError::internal)?;

        let ttl: Duration = self.cfg.drill_pack_url_ttl;
        let mut audio = Vec::with_capacity(stored.audio.len());
        for a in stored.audio {
            let url = self
                .reference_blobs
                .presign_get(&a.storage_key, ttl)
                .await
                .map_err(CoreError::internal)?;
            audio.push(PackAudio {
                item_id: a.item_id,
                accent: a.accent,
                url,
                sha256: a.sha256,
                bytes: a.bytes,
            });
        }
        Ok(DrillPackView {
            pack_id,
            version,
            created_at,
            items: stored.items,
            audio,
            expires_at: now + ttl,
        })
    }

    /// SHA-256 and size of a reference-audio object, computed once and cached.
    async fn audio_digest(&self, storage_key: &str) -> CoreResult<(String, u64)> {
        if let Some((sha, bytes)) = repo::mobile::digest_get(&self.pool, storage_key).await? {
            return Ok((sha, u64::try_from(bytes).unwrap_or(0)));
        }
        let data = self
            .reference_blobs
            .get(storage_key)
            .await
            .map_err(CoreError::internal)?
            .ok_or_else(|| CoreError::internal("reference audio object is missing"))?;
        let sha = hex(&sha256(&data));
        let bytes = data.len() as u64;
        repo::mobile::digest_put(
            &self.pool,
            storage_key,
            &sha,
            i64::try_from(bytes).unwrap_or(i64::MAX),
        )
        .await?;
        Ok((sha, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: u8) -> ItemRow {
        ItemRow {
            id: Uuid::from_bytes([n; 16]),
            content_id: format!("c{n:03}"),
            kind: "word".into(),
            text: "x".into(),
            phones: String::new(),
            skills: vec![],
            primary_skill: None,
            level: "A1".into(),
            l1_tags: vec![],
            phones_uk: String::new(),
            meta: serde_json::json!({}),
        }
    }

    #[test]
    fn choose_mixes_skills_then_fallback_without_duplicates() {
        let by_skill = vec![
            (1..=6).map(row).collect::<Vec<_>>(),
            (4..=8).map(row).collect(),
        ];
        let fallback: Vec<ItemRow> = (1..=30).map(row).collect();
        let out = choose(by_skill, fallback, 8);
        assert_eq!(out.len(), 8);
        let ids: HashSet<Uuid> = out.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), 8);
        // Round-robin: the first two picks come from different skills.
        assert_eq!(out[0].content_id, "c001");
        assert_eq!(out[1].content_id, "c004");
    }

    #[test]
    fn choose_with_no_skills_is_the_fallback() {
        let fallback: Vec<ItemRow> = (1..=10).map(row).collect();
        let out = choose(vec![], fallback, 5);
        let got: Vec<&str> = out.iter().map(|r| r.content_id.as_str()).collect();
        assert_eq!(got, ["c001", "c002", "c003", "c004", "c005"]);
    }

    #[test]
    fn pack_ids_are_stable() {
        let a = uuid_from(&sha256(b"x"));
        assert_eq!(a, uuid_from(&sha256(b"x")));
        assert_ne!(a, uuid_from(&sha256(b"y")));
    }
}
