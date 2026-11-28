//! Integration test against a real S3-compatible service (dev SeaweedFS).
//!
//! Skipped unless `BLOBSTORE_TEST_S3=1`. Defaults match the local dev stack
//! (`http://127.0.0.1:8333`); credentials come from the `S3_*` variables in `.env`.
//! Run: `BLOBSTORE_TEST_S3=1 cargo test -p clearspeak-blobstore --test s3_integration`

use std::time::Duration;

use bytes::Bytes;
use clearspeak_blobstore::{BlobError, BlobStore, S3BlobStore, S3Config};

fn enabled() -> bool {
    std::env::var("BLOBSTORE_TEST_S3").is_ok_and(|v| v == "1")
}

fn config() -> S3Config {
    let var = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_owned());
    S3Config {
        endpoint: var("S3_ENDPOINT", "http://127.0.0.1:8333"),
        region: var("S3_REGION", "us-east-1"),
        access_key_id: std::env::var("S3_ACCESS_KEY_ID")
            .expect("set S3_ACCESS_KEY_ID (see .env.example)"),
        secret_access_key: std::env::var("S3_SECRET_ACCESS_KEY")
            .expect("set S3_SECRET_ACCESS_KEY (see .env.example)"),
        force_path_style: true,
    }
}

#[tokio::test]
async fn s3_round_trip_and_presigned_put() {
    if !enabled() {
        eprintln!("skipped: set BLOBSTORE_TEST_S3=1 to run against SeaweedFS");
        return;
    }
    // One fixed bucket, deleted at the end: SeaweedFS dedicates a volume per bucket and the
    // dev container only has a handful, so a bucket per run would exhaust it.
    let bucket =
        std::env::var("BLOBSTORE_TEST_BUCKET").unwrap_or_else(|_| "audio-test-integration".into());
    let store = S3BlobStore::new(&config(), &bucket).unwrap();
    store.ensure_bucket().await.unwrap();
    store.ensure_bucket().await.unwrap(); // idempotent

    // put / get / missing / delete
    store
        .put("u1/a.wav", Bytes::from_static(b"RIFFdata"), "audio/wav")
        .await
        .unwrap();
    assert_eq!(
        store.get("u1/a.wav").await.unwrap(),
        Bytes::from_static(b"RIFFdata")
    );
    assert!(matches!(
        store.get("u1/missing").await,
        Err(BlobError::NotFound(_))
    ));
    store.delete("u1/a.wav").await.unwrap();
    assert!(matches!(
        store.get("u1/a.wav").await,
        Err(BlobError::NotFound(_))
    ));
    store.delete("u1/a.wav").await.unwrap(); // idempotent

    // presigned PUT with a plain HTTP client, then read back through the store and a presigned GET
    let http = reqwest::Client::new();
    let body = vec![7u8; 4096];
    let req = store
        .presign_put("u1/up load.webm", "audio/webm", Duration::from_secs(120))
        .await
        .unwrap();
    assert_eq!(req.method, "PUT");
    let mut r = http.put(&req.url).body(body.clone());
    for (k, v) in &req.headers {
        r = r.header(k, v);
    }
    let resp = r.send().await.unwrap();
    assert!(
        resp.status().is_success(),
        "presigned PUT: {}",
        resp.status()
    );
    assert_eq!(
        store.get("u1/up load.webm").await.unwrap().as_ref(),
        body.as_slice()
    );

    let url = store
        .presign_get("u1/up load.webm", Duration::from_secs(120))
        .await
        .unwrap();
    let got = http.get(&url).send().await.unwrap();
    assert!(got.status().is_success());
    assert_eq!(got.bytes().await.unwrap().as_ref(), body.as_slice());

    // A PUT with the wrong content type must be refused: it is part of the signature.
    let bad = http
        .put(&req.url)
        .header("content-type", "text/html")
        .body("x")
        .send()
        .await
        .unwrap();
    assert!(
        !bad.status().is_success(),
        "tampered content-type accepted: {}",
        bad.status()
    );

    // Tampered signature is refused.
    let tampered = url.replace("X-Amz-Signature=", "X-Amz-Signature=00");
    assert!(
        !http
            .get(&tampered)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );

    store.delete("u1/up load.webm").await.unwrap();
    store.delete_bucket().await.unwrap();
}
