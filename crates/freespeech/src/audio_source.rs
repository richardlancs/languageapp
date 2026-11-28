//! Where `FreeSpeechRequest.audio_key` audio comes from: the audio bucket
//! (`S3_ENDPOINT` + `S3_BUCKET_AUDIO`) or, without one, `SCORING_AUDIO_DIR`.
//! Same rules as the read-speech service: only gateway keys
//! `audio/<uuid>/<uuid>/normalised.wav` are fetched.

use std::path::PathBuf;
use std::sync::Arc;

/// Fetch errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// No object.
    #[error("audio key {0:?} not found")]
    NotFound(String),
    /// Not a gateway audio key.
    #[error("invalid audio key {0:?}")]
    InvalidKey(String),
    /// Store failed.
    #[error("audio store unavailable: {0}")]
    Unavailable(String),
}

/// Fetches stored WAV bytes by key.
#[async_trait::async_trait]
pub trait AudioFetch: Send + Sync + 'static {
    /// WAV bytes under `key`.
    async fn fetch(&self, key: &str) -> Result<Vec<u8>, FetchError>;
}

/// True for `audio/<uuid>/<uuid>/normalised.wav` with canonical UUIDs.
pub fn is_gateway_audio_key(key: &str) -> bool {
    let canonical =
        |s: &str| uuid::Uuid::parse_str(s).is_ok_and(|u| u.hyphenated().to_string() == s);
    let mut p = key.split('/');
    matches!(
        (p.next(), p.next(), p.next(), p.next(), p.next()),
        (Some("audio"), Some(u), Some(a), Some("normalised.wav"), None) if canonical(u) && canonical(a)
    )
}

/// Keys as paths under a directory.
#[derive(Debug, Clone)]
pub struct DirAudio(pub PathBuf);

#[async_trait::async_trait]
impl AudioFetch for DirAudio {
    async fn fetch(&self, key: &str) -> Result<Vec<u8>, FetchError> {
        if !is_gateway_audio_key(key) {
            return Err(FetchError::InvalidKey(key.into()));
        }
        match tokio::fs::read(self.0.join(key)).await {
            Ok(b) => Ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(FetchError::NotFound(key.into()))
            }
            Err(e) => Err(FetchError::Unavailable(e.to_string())),
        }
    }
}

/// Keys in a blob store.
pub struct BlobAudio(pub Arc<dyn clearspeak_blobstore::BlobStore>);

impl std::fmt::Debug for BlobAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BlobAudio")
    }
}

#[async_trait::async_trait]
impl AudioFetch for BlobAudio {
    async fn fetch(&self, key: &str) -> Result<Vec<u8>, FetchError> {
        use clearspeak_blobstore::BlobError;
        if !is_gateway_audio_key(key) {
            return Err(FetchError::InvalidKey(key.into()));
        }
        match self.0.get(key).await {
            Ok(b) => Ok(b.to_vec()),
            Err(BlobError::NotFound(_)) => Err(FetchError::NotFound(key.into())),
            Err(BlobError::Invalid(m)) => Err(FetchError::InvalidKey(m)),
            Err(e) => Err(FetchError::Unavailable(e.to_string())),
        }
    }
}

/// The audio source configured in the environment, if any.
pub fn from_env() -> Result<Option<Arc<dyn AudioFetch>>, String> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    match (var("S3_ENDPOINT"), var("S3_BUCKET_AUDIO")) {
        (Some(_), Some(bucket)) => {
            let store =
                clearspeak_blobstore::S3BlobStore::from_env(&bucket).map_err(|e| e.to_string())?;
            Ok(Some(Arc::new(BlobAudio(Arc::new(store)))))
        }
        _ => {
            Ok(var("SCORING_AUDIO_DIR")
                .map(|d| Arc::new(DirAudio(d.into())) as Arc<dyn AudioFetch>))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_gateway_keys() {
        let u = "8f9c6f6e-4c1b-4c8e-9d6a-0d8c4c1b2a3f";
        assert!(is_gateway_audio_key(&format!(
            "audio/{u}/{u}/normalised.wav"
        )));
        assert!(!is_gateway_audio_key(&format!(
            "audio/{u}/../normalised.wav"
        )));
        assert!(!is_gateway_audio_key("ref/us/x/y.wav"));
    }
}
