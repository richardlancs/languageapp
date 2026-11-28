//! Object storage client (S3-compatible; SeaweedFS locally) and in-memory test store.
//!
//! * [`BlobStore`]: the async trait the backend codes against.
//! * [`S3BlobStore`]: SeaweedFS, AWS S3 or Cloudflare R2, configured from environment variables.
//! * [`InMemoryBlobStore`]: for unit tests; presigned URLs use the `memory://` scheme.
//!
//! # Why `rusty-s3` + `reqwest`
//!
//! `aws-sdk-s3` pulls in a large dependency tree and codegen-heavy compile times; `rust-s3` drags
//! in more optional machinery than we need. `rusty-s3` (BSD-2-Clause, pure Rust, sans-IO) does
//! exactly two things we care about: SigV4 query-string presigning and building the requests.
//! Every operation, including `put`/`get`/`delete`, is a presigned URL executed by `reqwest`
//! with rustls (MIT/Apache-2.0, ring, no OpenSSL). Presigned PUT and GET for browsers and
//! the scorer come for free, and the same code path serves SeaweedFS, S3 and R2.

#![forbid(unsafe_code)]

mod memory;
mod s3;

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use time::OffsetDateTime;

pub use memory::InMemoryBlobStore;
pub use s3::{S3BlobStore, S3Config};

/// Errors from blob operations.
#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    /// No object under that key.
    #[error("blob not found: {0}")]
    NotFound(String),
    /// The key or other argument is not acceptable.
    #[error("invalid argument: {0}")]
    Invalid(String),
    /// Missing or malformed configuration.
    #[error("blobstore configuration: {0}")]
    Config(String),
    /// The storage service answered with an error status.
    #[error("storage returned HTTP {status}: {body}")]
    Backend {
        /// HTTP status code.
        status: u16,
        /// Start of the response body (truncated).
        body: String,
    },
    /// The request never completed (DNS, connect, TLS, timeout).
    #[error("storage transport error: {0}")]
    Transport(String),
}

/// Result alias for this crate.
pub type Result<T, E = BlobError> = std::result::Result<T, E>;

/// A request the client must send as-is: for a direct-to-storage upload from the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresignedRequest {
    /// HTTP method, always upper case (`PUT`).
    pub method: String,
    /// Full URL including the signature query parameters.
    pub url: String,
    /// Headers that must accompany the request (they are part of the signature).
    pub headers: BTreeMap<String, String>,
    /// When the URL stops working.
    pub expires_at: OffsetDateTime,
}

impl PresignedRequest {
    /// `expires_at` formatted as RFC 3339 (for JSON responses).
    pub fn expires_at_rfc3339(&self) -> String {
        self.expires_at
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default()
    }
}

/// Object storage used for learner recordings and reference audio.
///
/// A store is bound to one bucket. Keys are `/`-separated, 1 to 1024 bytes, without a leading `/`.
#[async_trait]
pub trait BlobStore: Send + Sync {
    /// Store `bytes` under `key` (overwrites).
    async fn put(&self, key: &str, bytes: Bytes, content_type: &str) -> Result<()>;

    /// Fetch the object, or [`BlobError::NotFound`].
    async fn get(&self, key: &str) -> Result<Bytes>;

    /// Size in bytes of the object, or `None` when it does not exist.
    ///
    /// The default implementation downloads the object; real stores override it with a cheap
    /// metadata request.
    async fn head(&self, key: &str) -> Result<Option<u64>> {
        match self.get(key).await {
            Ok(b) => Ok(Some(b.len() as u64)),
            Err(BlobError::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// A URL the client can `PUT` to. The returned headers (always `content-type`) must be sent.
    async fn presign_put(
        &self,
        key: &str,
        content_type: &str,
        ttl: Duration,
    ) -> Result<PresignedRequest>;

    /// A short-lived URL anyone can `GET`.
    async fn presign_get(&self, key: &str, ttl: Duration) -> Result<String>;

    /// Delete the object. Deleting a missing key succeeds.
    async fn delete(&self, key: &str) -> Result<()>;

    /// Create the bucket if it does not exist. A no-op for stores without buckets.
    async fn ensure_bucket(&self) -> Result<()> {
        Ok(())
    }
}

/// Shared key validation.
pub(crate) fn check_key(key: &str) -> Result<()> {
    if key.is_empty() || key.len() > 1024 || key.starts_with('/') || key.contains('\0') {
        return Err(BlobError::Invalid(format!("bad object key {key:?}")));
    }
    Ok(())
}

/// Longest presign lifetime SigV4 allows (7 days).
pub(crate) const MAX_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

pub(crate) fn check_ttl(ttl: Duration) -> Result<()> {
    if ttl.is_zero() || ttl > MAX_TTL {
        return Err(BlobError::Invalid(
            "ttl must be between 1 s and 7 days".into(),
        ));
    }
    Ok(())
}
