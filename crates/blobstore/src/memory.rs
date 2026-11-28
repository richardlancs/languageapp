//! In-memory [`BlobStore`] for tests.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use time::OffsetDateTime;

use crate::{BlobError, BlobStore, PresignedRequest, Result, check_key, check_ttl};

/// A `HashMap` behind a mutex. Presigned URLs look like `memory://bucket/key?expires=<unix>`
/// and are not fetchable; they exist so callers can assert on them.
#[derive(Debug, Default)]
pub struct InMemoryBlobStore {
    objects: Mutex<HashMap<String, (Bytes, String)>>,
}

impl InMemoryBlobStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The content type stored with `key`, if present.
    pub fn content_type(&self, key: &str) -> Option<String> {
        self.lock().get(key).map(|(_, ct)| ct.clone())
    }

    /// Number of stored objects.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// True when nothing is stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Bytes, String)>> {
        self.objects.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[async_trait]
impl BlobStore for InMemoryBlobStore {
    async fn put(&self, key: &str, bytes: Bytes, content_type: &str) -> Result<()> {
        check_key(key)?;
        self.lock()
            .insert(key.to_owned(), (bytes, content_type.to_owned()));
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Bytes> {
        check_key(key)?;
        self.lock()
            .get(key)
            .map(|(b, _)| b.clone())
            .ok_or_else(|| BlobError::NotFound(key.to_owned()))
    }

    async fn head(&self, key: &str) -> Result<Option<u64>> {
        check_key(key)?;
        Ok(self.lock().get(key).map(|(b, _)| b.len() as u64))
    }

    async fn presign_put(
        &self,
        key: &str,
        content_type: &str,
        ttl: Duration,
    ) -> Result<PresignedRequest> {
        check_key(key)?;
        check_ttl(ttl)?;
        let expires_at = OffsetDateTime::now_utc() + ttl;
        Ok(PresignedRequest {
            method: "PUT".into(),
            url: format!(
                "memory://bucket/{key}?expires={}",
                expires_at.unix_timestamp()
            ),
            headers: BTreeMap::from([("content-type".to_owned(), content_type.to_owned())]),
            expires_at,
        })
    }

    async fn presign_get(&self, key: &str, ttl: Duration) -> Result<String> {
        check_key(key)?;
        check_ttl(ttl)?;
        let expires_at = OffsetDateTime::now_utc() + ttl;
        Ok(format!(
            "memory://bucket/{key}?expires={}",
            expires_at.unix_timestamp()
        ))
    }

    async fn delete(&self, key: &str) -> Result<()> {
        check_key(key)?;
        self.lock().remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn round_trip() {
        let s = InMemoryBlobStore::new();
        s.put("a/b.wav", Bytes::from_static(b"hi"), "audio/wav")
            .await
            .unwrap();
        assert_eq!(s.get("a/b.wav").await.unwrap(), Bytes::from_static(b"hi"));
        assert_eq!(s.content_type("a/b.wav").as_deref(), Some("audio/wav"));
        assert!(matches!(s.get("nope").await, Err(BlobError::NotFound(_))));
        s.delete("a/b.wav").await.unwrap();
        s.delete("a/b.wav").await.unwrap();
        assert!(s.is_empty());
    }

    #[tokio::test]
    async fn head_reports_size() {
        let s = InMemoryBlobStore::new();
        assert_eq!(s.head("k").await.unwrap(), None);
        s.put("k", Bytes::from_static(b"abc"), "audio/wav")
            .await
            .unwrap();
        assert_eq!(s.head("k").await.unwrap(), Some(3));
    }

    #[tokio::test]
    async fn presign_shape_and_validation() {
        let s = InMemoryBlobStore::new();
        let r = s
            .presign_put("k", "audio/webm", Duration::from_secs(60))
            .await
            .unwrap();
        assert_eq!(r.method, "PUT");
        assert_eq!(r.headers["content-type"], "audio/webm");
        assert!(r.expires_at > OffsetDateTime::now_utc());
        assert!(
            s.presign_get("k", Duration::from_secs(60))
                .await
                .unwrap()
                .starts_with("memory://")
        );
        assert!(s.presign_get("", Duration::from_secs(60)).await.is_err());
        assert!(s.presign_get("k", Duration::ZERO).await.is_err());
        assert!(s.put("/abs", Bytes::new(), "x").await.is_err());
    }
}
