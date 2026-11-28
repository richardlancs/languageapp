//! Where `ScoreRequest.audio_key` audio comes from.
//!
//! The scoring service only needs "give me the bytes for this key". The
//! integration lead will implement [`AudioSource`] on top of
//! `clearspeak_blobstore::BlobStore::get` (S3 / SeaweedFS) when wiring the
//! stack; until then [`FsAudioSource`] serves keys from a local directory
//! (`SCORING_AUDIO_DIR`). The bytes must be the normalised 16 kHz mono WAV that
//! the api-gateway stored after `clearspeak_audio::normalise`.
//!
//! Error mapping in the gRPC service: [`AudioSourceError::NotFound`] ->
//! `NOT_FOUND`, [`AudioSourceError::InvalidKey`] -> `INVALID_ARGUMENT`,
//! [`AudioSourceError::Unavailable`] -> `UNAVAILABLE`.

use std::path::{Component, Path, PathBuf};

/// Errors fetching audio by key.
#[derive(Debug, thiserror::Error)]
pub enum AudioSourceError {
    /// No object under that key.
    #[error("audio key {0:?} not found")]
    NotFound(String),
    /// The key is malformed (empty, absolute, or escapes the root).
    #[error("invalid audio key {0:?}")]
    InvalidKey(String),
    /// The backing store failed.
    #[error("audio store unavailable: {0}")]
    Unavailable(String),
}

/// Fetches stored audio by object key.
#[async_trait::async_trait]
pub trait AudioSource: Send + Sync + 'static {
    /// Return the WAV bytes stored under `key`.
    async fn fetch(&self, key: &str) -> Result<Vec<u8>, AudioSourceError>;
}

/// Serves keys as relative paths under a root directory.
#[derive(Debug, Clone)]
pub struct FsAudioSource {
    root: PathBuf,
}

impl FsAudioSource {
    /// Serve files under `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn resolve(&self, key: &str) -> Result<PathBuf, AudioSourceError> {
        let p = Path::new(key);
        let ok = !key.is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)));
        if !ok {
            return Err(AudioSourceError::InvalidKey(key.to_owned()));
        }
        Ok(self.root.join(p))
    }
}

#[async_trait::async_trait]
impl AudioSource for FsAudioSource {
    async fn fetch(&self, key: &str) -> Result<Vec<u8>, AudioSourceError> {
        let path = self.resolve(key)?;
        match tokio::fs::read(&path).await {
            Ok(b) => Ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(AudioSourceError::NotFound(key.to_owned()))
            }
            Err(e) => Err(AudioSourceError::Unavailable(e.to_string())),
        }
    }
}

/// Whether `key` has the layout the gateway writes: `audio/<user uuid>/<attempt uuid>/normalised.wav`
/// (see `clearspeak_core::attempts::normalised_key`). Anything else is refused so a caller
/// of the scoring service cannot read arbitrary objects from the bucket.
pub fn is_gateway_audio_key(key: &str) -> bool {
    let mut parts = key.split('/');
    let canonical_uuid =
        |s: &str| uuid::Uuid::parse_str(s).is_ok_and(|u| u.hyphenated().to_string() == s);
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()),
        (Some("audio"), Some(u), Some(a), Some("normalised.wav"), None)
            if canonical_uuid(u) && canonical_uuid(a)
    )
}

/// Whether `key` has the reference-audio layout the TTS pipeline and seed loader write
/// (`ml/tts/generate.py`): `ref/<us|uk>[-slow]/<backend>/<content_id>.wav`, where the backend
/// and content ID are 1 to 64 characters of `[a-z0-9_-]` (no dots, so no `..`). Reference
/// objects live in the reference bucket and are content, not learner data.
pub fn is_reference_audio_key(key: &str) -> bool {
    let name_ok = |s: &str| {
        (1..=64).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    };
    let mut parts = key.split('/');
    match (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) {
        (Some("ref"), Some(accent), Some(backend), Some(file), None) => {
            matches!(accent, "us" | "uk" | "us-slow" | "uk-slow")
                && name_ok(backend)
                && file.strip_suffix(".wav").is_some_and(name_ok)
        }
        _ => false,
    }
}

/// Which keys a [`BlobAudioSource`] serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPolicy {
    /// Learner recordings: [`is_gateway_audio_key`] (the audio bucket).
    LearnerAudio,
    /// Item reference recordings: [`is_reference_audio_key`] (the reference bucket).
    Reference,
}

impl KeyPolicy {
    /// Whether the policy admits `key`.
    pub fn allows(self, key: &str) -> bool {
        match self {
            KeyPolicy::LearnerAudio => is_gateway_audio_key(key),
            KeyPolicy::Reference => is_reference_audio_key(key),
        }
    }
}

/// Serves keys from an object store bucket (S3 / SeaweedFS in local dev).
pub struct BlobAudioSource {
    store: std::sync::Arc<dyn clearspeak_blobstore::BlobStore>,
    policy: KeyPolicy,
}

impl BlobAudioSource {
    /// Serve learner-recording keys from `store` (the audio bucket).
    pub fn new(store: std::sync::Arc<dyn clearspeak_blobstore::BlobStore>) -> Self {
        Self {
            store,
            policy: KeyPolicy::LearnerAudio,
        }
    }

    /// Serve reference-recording keys from `store` (the reference bucket).
    pub fn reference(store: std::sync::Arc<dyn clearspeak_blobstore::BlobStore>) -> Self {
        Self {
            store,
            policy: KeyPolicy::Reference,
        }
    }
}

#[async_trait::async_trait]
impl AudioSource for BlobAudioSource {
    async fn fetch(&self, key: &str) -> Result<Vec<u8>, AudioSourceError> {
        use clearspeak_blobstore::BlobError;
        if !self.policy.allows(key) {
            return Err(AudioSourceError::InvalidKey(key.to_owned()));
        }
        match self.store.get(key).await {
            Ok(b) => Ok(b.to_vec()),
            Err(BlobError::NotFound(_)) => Err(AudioSourceError::NotFound(key.to_owned())),
            Err(BlobError::Invalid(m)) => Err(AudioSourceError::InvalidKey(m)),
            Err(e) => Err(AudioSourceError::Unavailable(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_keys_are_strict() {
        for ok in [
            "ref/us/macos-say/mp-add-odd.wav",
            "ref/uk-slow/piper_v1/s-84ad6bd7.wav",
        ] {
            assert!(is_reference_audio_key(ok), "{ok}");
            assert!(KeyPolicy::Reference.allows(ok));
            assert!(!KeyPolicy::LearnerAudio.allows(ok));
        }
        for bad in [
            "",
            "ref/us/x.wav",
            "ref/fr/b/x.wav",
            "ref/us/b/../x.wav",
            "ref/us/b/x.wav/y",
            "ref/us/B/x.wav",
            "ref/us/b/x.mp3",
            "ref/us/b/.wav",
            "/ref/us/b/x.wav",
            "audio/00000000-0000-0000-0000-000000000000/00000000-0000-0000-0000-000000000000/normalised.wav",
            "ref/us/b/x%2e.wav",
        ] {
            assert!(!is_reference_audio_key(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn fs_source_reads_and_rejects_escapes() {
        let dir = std::env::temp_dir().join(format!("cs-audio-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(dir.join("a/x.wav"), b"RIFF").unwrap();
        let src = FsAudioSource::new(&dir);
        assert_eq!(src.fetch("a/x.wav").await.unwrap(), b"RIFF");
        assert!(matches!(
            src.fetch("a/missing.wav").await,
            Err(AudioSourceError::NotFound(_))
        ));
        for bad in ["", "../etc/passwd", "/etc/passwd", "a/../../x"] {
            assert!(
                matches!(src.fetch(bad).await, Err(AudioSourceError::InvalidKey(_))),
                "{bad}"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn blob_source_only_serves_gateway_keys() {
        use clearspeak_blobstore::{BlobStore, InMemoryBlobStore};
        let store = std::sync::Arc::new(InMemoryBlobStore::new());
        let good = "audio/6f1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f10/0a1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f11/normalised.wav";
        store
            .put(good, bytes::Bytes::from_static(b"RIFF"), "audio/wav")
            .await
            .unwrap();
        store
            .put(
                "secret/other",
                bytes::Bytes::from_static(b"x"),
                "text/plain",
            )
            .await
            .unwrap();
        let src = BlobAudioSource::new(store);
        assert_eq!(src.fetch(good).await.unwrap(), b"RIFF");
        for bad in [
            "",
            "secret/other",
            "audio/x/y/normalised.wav",
            "audio/6f1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f10/0a1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f11/original",
            "audio/6f1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f10/0a1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f11/normalised.wav/x",
            "/audio/6f1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f10/0a1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f11/normalised.wav",
            "audio/6F1C1C3E-1D2B-4C1E-9A55-0D5C8B7B2F10/0a1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f11/normalised.wav",
        ] {
            assert!(
                matches!(src.fetch(bad).await, Err(AudioSourceError::InvalidKey(_))),
                "{bad}"
            );
        }
    }
}
