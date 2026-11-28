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

/// Serves keys from an object store bucket (S3 / SeaweedFS in local dev).
pub struct BlobAudioSource {
    store: std::sync::Arc<dyn clearspeak_blobstore::BlobStore>,
}

impl BlobAudioSource {
    /// Serve keys from `store`.
    pub fn new(store: std::sync::Arc<dyn clearspeak_blobstore::BlobStore>) -> Self {
        Self { store }
    }
}

#[async_trait::async_trait]
impl AudioSource for BlobAudioSource {
    async fn fetch(&self, key: &str) -> Result<Vec<u8>, AudioSourceError> {
        use clearspeak_blobstore::BlobError;
        if key.is_empty() || key.contains("..") {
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
}
