//! A deliberately small S3 client: path-style `HEAD`/`PUT` object and `PUT` bucket with AWS Signature V4 over
//! plain HTTP/1.1.
//!
//! INTEGRATION POINT: `clearspeak-blobstore` (another branch) will own object storage. When it lands, replace this
//! module with its `put` call. This one exists only so the seed binary can upload reference audio to the dev
//! SeaweedFS (`http://127.0.0.1:8333`) without waiting for that crate. It speaks `http://` only; use a real
//! client for TLS endpoints.

use anyhow::{Context, Result, bail};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

type HmacSha256 = Hmac<Sha256>;

/// Connection settings (from `S3_ENDPOINT`, `S3_REGION`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY`).
#[derive(Debug, Clone)]
pub struct S3Config {
    /// `http://host:port`.
    pub endpoint: String,
    /// Signing region.
    pub region: String,
    /// Access key ID.
    pub access_key: String,
    /// Secret access key.
    pub secret_key: String,
}

/// Result of a request: status code and the response headers we care about.
#[derive(Debug)]
pub struct Response {
    /// HTTP status.
    pub status: u16,
    /// `Content-Length`, if present.
    pub content_length: Option<u64>,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut m = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

fn percent_encode_path(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Build the `Authorization` header and `x-amz-*` values for a request (pure, so it can be tested).
pub fn sign(
    cfg: &S3Config,
    method: &str,
    host: &str,
    path: &str,
    payload: &[u8],
    amz_date: &str,
) -> (String, String) {
    let payload_hash = hex(&Sha256::digest(payload));
    let canonical_path = percent_encode_path(path);
    let canonical_headers =
        format!("host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n");
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical = format!(
        "{method}\n{canonical_path}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let day = &amz_date[..8];
    let scope = format!("{day}/{}/s3/aws4_request", cfg.region);
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        hex(&Sha256::digest(canonical.as_bytes()))
    );
    let k = hmac(format!("AWS4{}", cfg.secret_key).as_bytes(), day);
    let k = hmac(&k, &cfg.region);
    let k = hmac(&k, "s3");
    let k = hmac(&k, "aws4_request");
    let sig = hex(&hmac(&k, &to_sign));
    let auth = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={sig}",
        cfg.access_key
    );
    (auth, payload_hash)
}

fn amz_now() -> String {
    let t = time::OffsetDateTime::now_utc();
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

impl S3Config {
    fn host_port(&self) -> Result<(String, String)> {
        let rest = self
            .endpoint
            .strip_prefix("http://")
            .context("only http:// endpoints are supported by the seed's built-in S3 client")?;
        let hostport = rest.trim_end_matches('/');
        let (host, port) = hostport.split_once(':').unwrap_or((hostport, "80"));
        Ok((host.to_string(), port.to_string()))
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        content_type: Option<&str>,
    ) -> Result<Response> {
        let (host, port) = self.host_port()?;
        let host_header = if port == "80" {
            host.clone()
        } else {
            format!("{host}:{port}")
        };
        let date = amz_now();
        let (auth, payload_hash) = sign(self, method, &host_header, path, body, &date);
        let mut req = format!(
            "{method} {} HTTP/1.1\r\nHost: {host_header}\r\nx-amz-date: {date}\r\nx-amz-content-sha256: {payload_hash}\r\nAuthorization: {auth}\r\nContent-Length: {}\r\nConnection: close\r\n",
            percent_encode_path(path),
            body.len()
        );
        if let Some(ct) = content_type {
            req.push_str(&format!("Content-Type: {ct}\r\n"));
        }
        req.push_str("\r\n");
        let mut stream = TcpStream::connect(format!("{host}:{port}"))
            .await
            .with_context(|| format!("connecting to {}", self.endpoint))?;
        stream.write_all(req.as_bytes()).await?;
        stream.write_all(body).await?;
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await?;
        let head_end = buf
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .context("malformed HTTP response")?;
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let mut lines = head.lines();
        let status: u16 = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .context("bad status line")?;
        let content_length = lines
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.trim().parse().ok());
        Ok(Response {
            status,
            content_length,
        })
    }

    /// Create the bucket if it does not exist (idempotent).
    pub async fn ensure_bucket(&self, bucket: &str) -> Result<()> {
        let head = self
            .request("HEAD", &format!("/{bucket}"), b"", None)
            .await?;
        if head.status == 200 {
            return Ok(());
        }
        let put = self
            .request("PUT", &format!("/{bucket}"), b"", None)
            .await?;
        if !(200..300).contains(&put.status) && put.status != 409 {
            bail!("creating bucket {bucket} failed with HTTP {}", put.status);
        }
        Ok(())
    }

    /// Upload `body` to `bucket/key` unless an object of the same size is already there. Returns true if it uploaded.
    pub async fn put_if_changed(
        &self,
        bucket: &str,
        key: &str,
        body: &[u8],
        content_type: &str,
    ) -> Result<bool> {
        let path = format!("/{bucket}/{key}");
        let head = self.request("HEAD", &path, b"", None).await?;
        if head.status == 200 && head.content_length == Some(body.len() as u64) {
            return Ok(false);
        }
        let put = self.request("PUT", &path, body, Some(content_type)).await?;
        if !(200..300).contains(&put.status) {
            bail!("PUT {path} failed with HTTP {}", put.status);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_is_stable_and_shaped_like_sigv4() {
        let cfg = S3Config {
            endpoint: "http://127.0.0.1:8333".into(),
            region: "us-east-1".into(),
            access_key: "AKIDEXAMPLE".into(),
            secret_key: "secret".into(),
        };
        let (a1, h1) = sign(
            &cfg,
            "PUT",
            "127.0.0.1:8333",
            "/b/ref/us/x.wav",
            b"abc",
            "20261127T120000Z",
        );
        let (a2, _) = sign(
            &cfg,
            "PUT",
            "127.0.0.1:8333",
            "/b/ref/us/x.wav",
            b"abc",
            "20261127T120000Z",
        );
        assert_eq!(a1, a2);
        assert_eq!(
            h1, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "sha256 of 'abc'"
        );
        assert!(a1.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20261127/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="));
        let (a3, _) = sign(
            &cfg,
            "PUT",
            "127.0.0.1:8333",
            "/b/ref/us/y.wav",
            b"abc",
            "20261127T120000Z",
        );
        assert_ne!(a1, a3, "the path is part of the signature");
    }

    #[test]
    fn rejects_https() {
        let cfg = S3Config {
            endpoint: "https://s3.example.com".into(),
            region: "r".into(),
            access_key: "a".into(),
            secret_key: "s".into(),
        };
        assert!(cfg.host_port().is_err());
    }
}
