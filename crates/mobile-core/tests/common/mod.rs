//! Helpers shared by the host tests.
#![allow(dead_code)]

use std::path::PathBuf;

use clearspeak_mobile_core::MobileCoreConfig;

/// The repo's `content/` directory.
pub fn content_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

/// The repo root.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A config for the given content dir, no model path.
pub fn config() -> MobileCoreConfig {
    MobileCoreConfig {
        content_dir: content_dir().display().to_string(),
        model_path: None,
        model_vocab_path: None,
        model_version: None,
        mdd_model_path: None,
        lexicon_path: None,
        l1: Some("zh".into()),
        accent: "us".into(),
        threads: 1,
    }
}

/// Convert a content-bank JSONL row into the API `Item` JSON a drill-pack
/// manifest carries (plus the bank's `words`, for per-word phones).
pub fn bank_row_to_item(row: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "id": row["id"],
        "content_id": row["content_id"],
        "type": row["kind"],
        "text": row["text"],
        "phones": row["phones"]["us"],
        "skills": row["skills"],
        "primary_skill": row["primary_skill"],
        "level": row["level"],
        "l1_tags": row["l1_tags"],
        "words": row["words"],
    })
}

/// The first `n` rows of a content-bank file, as API items.
pub fn bank_items(file: &str, n: usize) -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(content_dir().join("bank").join(file)).unwrap();
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .take(n)
        .map(|l| bank_row_to_item(&serde_json::from_str(l).unwrap()))
        .collect()
}

/// Lowercase hex SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A unique empty temp directory under the cargo target dir.
pub fn temp_dir(name: &str) -> PathBuf {
    let d =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// PCM16 LE bytes of 16 kHz samples.
pub fn pcm16(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|v| ((v * 32768.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes())
        .collect()
}

/// `lead` s of near-silence, `tone` s of a 220 Hz tone at amplitude `amp`, `lead` s of near-silence.
pub fn tone(lead: f32, tone: f32, amp: f32) -> Vec<f32> {
    let n_lead = (lead * 16_000.0) as usize;
    let n_tone = (tone * 16_000.0) as usize;
    let mut out = Vec::with_capacity(2 * n_lead + n_tone);
    // Deterministic low-level noise floor.
    let mut seed = 12345u32;
    let mut noise = move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        ((seed >> 16) as f32 / 32768.0 - 1.0) * 0.001
    };
    for _ in 0..n_lead {
        out.push(noise());
    }
    for i in 0..n_tone {
        let t = i as f32 / 16_000.0;
        out.push(amp * (2.0 * std::f32::consts::PI * 220.0 * t).sin() + noise());
    }
    for _ in 0..n_lead {
        out.push(noise());
    }
    out
}
