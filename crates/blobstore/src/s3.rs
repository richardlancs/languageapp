//! S3-compatible implementation (SeaweedFS, AWS S3, Cloudflare R2).

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use reqwest::StatusCode;
use rusty_s3::actions::{
    CreateBucket, DeleteBucket, DeleteObject, GetObject, HeadBucket, HeadObject, PutObject,
    S3Action,
};
use rusty_s3::{Bucket, Credentials, UrlStyle};
use time::OffsetDateTime;
use url::Url;

use crate::{BlobError, BlobStore, PresignedRequest, Result, check_key, check_ttl};

/// Lifetime of the throwaway presigned URLs used for server-side operations.
const INTERNAL_TTL: Duration = Duration::from_secs(60);

/// Connection settings. Read from the environment with [`S3Config::from_env`]:
/// `S3_ENDPOINT`, `S3_REGION` (default `us-east-1`; use `auto` for R2), `S3_ACCESS_KEY_ID`,
/// `S3_SECRET_ACCESS_KEY`, `S3_FORCE_PATH_STYLE` (default `true`; SeaweedFS needs it).
#[derive(Clone)]
pub struct S3Config {
    /// Service URL, e.g. `http://127.0.0.1:8333`.
    pub endpoint: String,
    /// Signing region.
    pub region: String,
    /// Access key id.
    pub access_key_id: String,
    /// Secret access key (never logged).
    pub secret_access_key: String,
    /// Use `endpoint/bucket/key` URLs instead of `bucket.endpoint/key`.
    pub force_path_style: bool,
}

impl fmt::Debug for S3Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Config")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"<redacted>")
            .field("force_path_style", &self.force_path_style)
            .finish()
    }
}

impl S3Config {
    /// Read the configuration from environment variables.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let need = |k: &str| {
            get(k)
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| BlobError::Config(format!("{k} is not set")))
        };
        let force_path_style = match get("S3_FORCE_PATH_STYLE").as_deref().map(str::trim) {
            None | Some("") => true,
            Some(v) => match v.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => true,
                "0" | "false" | "no" | "off" => false,
                other => {
                    return Err(BlobError::Config(format!(
                        "S3_FORCE_PATH_STYLE must be true or false, got {other:?}"
                    )));
                }
            },
        };
        Ok(Self {
            endpoint: need("S3_ENDPOINT")?,
            region: get("S3_REGION")
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| "us-east-1".into()),
            access_key_id: need("S3_ACCESS_KEY_ID")?,
            secret_access_key: need("S3_SECRET_ACCESS_KEY")?,
            force_path_style,
        })
    }
}

/// A [`BlobStore`] bound to one bucket of an S3-compatible service.
pub struct S3BlobStore {
    bucket: Bucket,
    creds: Credentials,
    http: reqwest::Client,
}

impl fmt::Debug for S3BlobStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3BlobStore")
            .field("bucket", &self.bucket.name())
            .finish_non_exhaustive()
    }
}

impl S3BlobStore {
    /// Connect to `bucket` using `config`. No network traffic happens here.
    pub fn new(config: &S3Config, bucket: &str) -> Result<Self> {
        let endpoint: Url = config
            .endpoint
            .parse()
            .map_err(|e| BlobError::Config(format!("S3_ENDPOINT is not a URL: {e}")))?;
        let style = if config.force_path_style {
            UrlStyle::Path
        } else {
            UrlStyle::VirtualHost
        };
        let bucket = Bucket::new(endpoint, style, bucket.to_owned(), config.region.clone())
            .map_err(|e| BlobError::Config(format!("S3_ENDPOINT: {e}")))?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| BlobError::Config(format!("http client: {e}")))?;
        Ok(Self {
            bucket,
            creds: Credentials::new(
                config.access_key_id.clone(),
                config.secret_access_key.clone(),
            ),
            http,
        })
    }

    /// [`S3BlobStore::new`] with [`S3Config::from_env`]. Callers pass `S3_BUCKET_AUDIO` or
    /// `S3_BUCKET_REFERENCE` as `bucket`.
    pub fn from_env(bucket: &str) -> Result<Self> {
        Self::new(&S3Config::from_env()?, bucket)
    }

    /// The bucket this store writes to.
    pub fn bucket_name(&self) -> &str {
        self.bucket.name()
    }

    /// Delete the (empty) bucket. Meant for test cleanup; a missing bucket is not an error.
    pub async fn delete_bucket(&self) -> Result<()> {
        let url = DeleteBucket::new(&self.bucket, &self.creds).sign(INTERNAL_TTL);
        let resp = self.http.delete(url).send().await.map_err(transport)?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        Self::check(resp).await.map(drop)
    }

    async fn check(resp: reqwest::Response) -> Result<reqwest::Response> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let mut body = resp.text().await.unwrap_or_default();
        body.truncate(300);
        Err(BlobError::Backend {
            status: status.as_u16(),
            body,
        })
    }
}

fn transport(e: reqwest::Error) -> BlobError {
    // Strip the URL: it carries the presigned signature.
    BlobError::Transport(e.without_url().to_string())
}

#[async_trait]
impl BlobStore for S3BlobStore {
    async fn put(&self, key: &str, bytes: Bytes, content_type: &str) -> Result<()> {
        check_key(key)?;
        let mut action = PutObject::new(&self.bucket, Some(&self.creds), key);
        action
            .headers_mut()
            .insert("content-type", content_type.to_owned());
        let url = action.sign(INTERNAL_TTL);
        let resp = self
            .http
            .put(url)
            .header("content-type", content_type)
            .body(bytes)
            .send()
            .await
            .map_err(transport)?;
        Self::check(resp).await.map(drop)
    }

    async fn get(&self, key: &str) -> Result<Bytes> {
        check_key(key)?;
        let url = GetObject::new(&self.bucket, Some(&self.creds), key).sign(INTERNAL_TTL);
        let resp = self.http.get(url).send().await.map_err(transport)?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Err(BlobError::NotFound(key.to_owned()));
        }
        Self::check(resp).await?.bytes().await.map_err(transport)
    }

    async fn head(&self, key: &str) -> Result<Option<u64>> {
        check_key(key)?;
        let url = HeadObject::new(&self.bucket, Some(&self.creds), key).sign(INTERNAL_TTL);
        let resp = self.http.head(url).send().await.map_err(transport)?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let resp = Self::check(resp).await?;
        let len = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or_else(|| BlobError::Transport("HEAD response without content-length".into()))?;
        Ok(Some(len))
    }

    async fn presign_put(
        &self,
        key: &str,
        content_type: &str,
        ttl: Duration,
    ) -> Result<PresignedRequest> {
        check_key(key)?;
        check_ttl(ttl)?;
        let mut action = PutObject::new(&self.bucket, Some(&self.creds), key);
        action
            .headers_mut()
            .insert("content-type", content_type.to_owned());
        let url = action.sign(ttl);
        Ok(PresignedRequest {
            method: "PUT".into(),
            url: url.to_string(),
            headers: BTreeMap::from([("content-type".to_owned(), content_type.to_owned())]),
            expires_at: OffsetDateTime::now_utc() + ttl,
        })
    }

    async fn presign_get(&self, key: &str, ttl: Duration) -> Result<String> {
        check_key(key)?;
        check_ttl(ttl)?;
        Ok(GetObject::new(&self.bucket, Some(&self.creds), key)
            .sign(ttl)
            .to_string())
    }

    async fn delete(&self, key: &str) -> Result<()> {
        check_key(key)?;
        let url = DeleteObject::new(&self.bucket, Some(&self.creds), key).sign(INTERNAL_TTL);
        let resp = self.http.delete(url).send().await.map_err(transport)?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        Self::check(resp).await.map(drop)
    }

    async fn ensure_bucket(&self) -> Result<()> {
        let head = HeadBucket::new(&self.bucket, Some(&self.creds)).sign(INTERNAL_TTL);
        let resp = self.http.head(head).send().await.map_err(transport)?;
        if resp.status().is_success() {
            return Ok(());
        }
        if resp.status() != StatusCode::NOT_FOUND {
            return Self::check(resp).await.map(drop);
        }
        let create = CreateBucket::new(&self.bucket, &self.creds).sign(INTERNAL_TTL);
        let resp = self.http.put(create).send().await.map_err(transport)?;
        // 409 means someone created it between our HEAD and PUT.
        if resp.status() == StatusCode::CONFLICT {
            return Ok(());
        }
        Self::check(resp).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pairs: &[(&str, &str)]) -> Result<S3Config> {
        S3Config::from_lookup(|k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn config_defaults_and_errors() {
        let c = cfg(&[
            ("S3_ENDPOINT", "http://x:1"),
            ("S3_ACCESS_KEY_ID", "a"),
            ("S3_SECRET_ACCESS_KEY", "s"),
        ])
        .unwrap();
        assert_eq!((c.region.as_str(), c.force_path_style), ("us-east-1", true));
        assert!(!format!("{c:?}").contains("\"s\""));
        let e = cfg(&[("S3_ACCESS_KEY_ID", "a")]).unwrap_err().to_string();
        assert!(e.contains("S3_ENDPOINT"), "{e}");
        let c = cfg(&[
            ("S3_ENDPOINT", "http://x"),
            ("S3_ACCESS_KEY_ID", "a"),
            ("S3_SECRET_ACCESS_KEY", "s"),
            ("S3_FORCE_PATH_STYLE", "false"),
        ])
        .unwrap();
        assert!(!c.force_path_style);
        assert!(
            cfg(&[
                ("S3_ENDPOINT", "http://x"),
                ("S3_ACCESS_KEY_ID", "a"),
                ("S3_SECRET_ACCESS_KEY", "s"),
                ("S3_FORCE_PATH_STYLE", "maybe")
            ])
            .is_err()
        );
    }

    #[tokio::test]
    async fn presigned_urls_are_signed_and_path_style() {
        let c = cfg(&[
            ("S3_ENDPOINT", "http://127.0.0.1:8333"),
            ("S3_ACCESS_KEY_ID", "k"),
            ("S3_SECRET_ACCESS_KEY", "s"),
        ])
        .unwrap();
        let s = S3BlobStore::new(&c, "audio").unwrap();
        let r = s
            .presign_put("u/1 2.webm", "audio/webm", Duration::from_secs(300))
            .await
            .unwrap();
        assert!(
            r.url
                .starts_with("http://127.0.0.1:8333/audio/u/1%202.webm?"),
            "{}",
            r.url
        );
        assert!(r.url.contains("X-Amz-Signature=") && r.url.contains("X-Amz-Expires=300"));
        assert!(
            r.url.contains("content-type"),
            "content-type must be a signed header: {}",
            r.url
        );
        assert_eq!(r.headers["content-type"], "audio/webm");
        assert!(
            S3BlobStore::new(
                &cfg(&[
                    ("S3_ENDPOINT", "ftp://x"),
                    ("S3_ACCESS_KEY_ID", "a"),
                    ("S3_SECRET_ACCESS_KEY", "s")
                ])
                .unwrap(),
                "b"
            )
            .is_err()
        );
    }
}
