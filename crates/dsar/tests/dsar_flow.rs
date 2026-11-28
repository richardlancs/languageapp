//! End-to-end DSAR tests against Postgres `cs3_security` and an in-memory blob store.
#![allow(missing_docs)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use clearspeak_blobstore::BlobStore;
use clearspeak_dsar::zipw::read_stored;
use clearspeak_dsar::{DsarError, DsarKind, DsarStatus, ExportManifest};
use common::*;
use time::OffsetDateTime;
use uuid::Uuid;

async fn count(pool: &sqlx::PgPool, sql: &str, id: Uuid) -> i64 {
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn export_contains_everything_and_nothing_else() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let b = seed_user(&pool, blobs.as_ref()).await;
    let svc = service(&pool, blobs.clone());

    let job = svc.request_export(a.user).await.unwrap();
    assert_eq!(job.status, DsarStatus::Queued);
    // One open export per learner.
    assert!(matches!(
        svc.request_export(a.user).await,
        Err(DsarError::InvalidState(_))
    ));
    let now = OffsetDateTime::now_utc();
    let r = svc.run_once(now).await.unwrap();
    assert_eq!(r.exports_ready, 1, "{r:?}");

    let job = svc.get(a.user, job.id).await.unwrap();
    assert_eq!(job.status, DsarStatus::Ready);
    assert!(job.size_bytes.unwrap() > 0);
    let exp = job.expires_at.unwrap();
    // Expiry is set from the worker's clock and stored at microsecond precision.
    let left = (exp - now).whole_minutes();
    assert!(
        (24 * 60 - 1..=24 * 60 + 1).contains(&left),
        "expires in {left} min"
    );

    // Another learner cannot see or download it.
    assert_eq!(svc.get(b.user, job.id).await, Err(DsarError::NotFound));
    assert_eq!(
        svc.download_url(b.user, job.id).await,
        Err(DsarError::NotFound)
    );
    assert!(
        svc.download_url(a.user, job.id)
            .await
            .unwrap()
            .contains(&job.id.to_string())
    );

    let archive = blobs
        .get(&format!("dsar/{}/{}.zip", a.user, job.id))
        .await
        .unwrap();
    let files = read_stored(&archive).unwrap();
    let get = |n: &str| files.iter().find(|(f, _)| f == n).map(|(_, d)| d.clone());
    let manifest: ExportManifest = serde_json::from_slice(&get("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest.user_id, a.user);
    for t in [
        "users",
        "user_profiles",
        "consents",
        "oauth_identities",
        "sessions",
        "attempts",
        "attempt_results",
        "phone_results",
        "attempt_prosody",
        "coach_messages",
        "mastery_states",
        "skill_evidence",
        "mastery_daily",
        "analytics_events",
        "dsar_jobs",
        "billing_customers",
        "subscriptions",
        "usage_daily",
        "billing_events",
    ] {
        let n = manifest
            .tables
            .iter()
            .find(|(x, _)| x == t)
            .unwrap_or_else(|| panic!("{t} missing"))
            .1;
        assert!(n >= 1, "{t} has no rows in export");
        assert!(get(&format!("data/{t}.json")).is_some());
    }
    assert!(
        manifest
            .audio_files
            .contains(&format!("audio/{}.wav", a.attempt))
    );
    assert_eq!(
        get(&format!("audio/{}.wav", a.attempt)).unwrap(),
        b"RIFF-NORMALISED"
    );
    assert_eq!(
        get(&format!("audio/{}.original", a.attempt)).unwrap(),
        b"ORIGINAL-AUDIO"
    );

    let all: String = files
        .iter()
        .filter(|(n, _)| n.starts_with("data/"))
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .collect();
    assert!(all.contains(&a.email));
    assert!(!all.contains("SECRET-HASH"), "password hash leaked");
    assert!(!all.contains("token_hash") && !all.contains("csrf_hash"));
    assert!(!all.contains("\"archive_key\""));
    assert!(
        !all.contains(&b.user.to_string()) && !all.contains(&b.email),
        "other learner leaked"
    );
    assert!(
        manifest
            .redacted_columns
            .contains(&"password_hash".to_string())
    );

    // A ready export does not block a fresh request after it expires.
    let r = svc.run_once(now + time::Duration::hours(25)).await.unwrap();
    assert_eq!(r.exports_expired, 1);
    assert!(
        blobs
            .head(&format!("dsar/{}/{}.zip", a.user, job.id))
            .await
            .unwrap()
            .is_none()
    );
    let j2 = svc.get(a.user, job.id).await.unwrap();
    assert_eq!(j2.status, DsarStatus::Completed);
    assert_eq!(
        svc.download_url(a.user, job.id).await,
        Err(DsarError::NotFound)
    );
    assert!(svc.request_export(a.user).await.is_ok());

    cleanup(&pool, &[a.user, b.user]).await;
}

#[tokio::test]
async fn expired_link_is_refused_even_before_the_sweeper_runs() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let svc = service(&pool, blobs.clone());
    let job = svc.request_export(a.user).await.unwrap();
    let t0 = OffsetDateTime::now_utc() - time::Duration::hours(30);
    svc.run_once(t0).await.unwrap();
    // expires_at = t0 + 24 h is in the past, sweeper not yet run (run_once above ran at t0).
    assert_eq!(
        svc.download_url(a.user, job.id).await,
        Err(DsarError::NotFound)
    );
    cleanup(&pool, &[a.user]).await;
}

#[tokio::test]
async fn delete_end_to_end_with_verification() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let b = seed_user(&pool, blobs.as_ref()).await;
    let sink = Arc::new(RecordingSink::default());
    let svc = service(&pool, blobs.clone()).with_sink(sink.clone());

    // An earlier export exists; its archive must go too.
    let ex = svc.request_export(a.user).await.unwrap();
    svc.run_once(OffsetDateTime::now_utc()).await.unwrap();
    let ex_key = format!("dsar/{}/{}.zip", a.user, ex.id);
    assert!(blobs.head(&ex_key).await.unwrap().is_some());

    let job = svc.request_delete(a.user).await.unwrap();
    assert_eq!(job.status, DsarStatus::Scheduled);
    let days = (job.scheduled_for.unwrap() - OffsetDateTime::now_utc()).whole_days();
    assert!((6..=7).contains(&days));
    // Account blocked and every session revoked at request time.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM auth_sessions WHERE user_id = $1 AND revoked_at IS NULL",
            a.user
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM users WHERE id = $1 AND deleted_at IS NOT NULL",
            a.user
        )
        .await,
        1
    );
    assert!(matches!(
        svc.request_delete(a.user).await,
        Err(DsarError::InvalidState(_))
    ));

    // Grace period: the worker leaves it alone.
    let r = svc
        .run_once(OffsetDateTime::now_utc() + time::Duration::days(3))
        .await
        .unwrap();
    assert_eq!(r.deletes_completed, 0);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM attempts WHERE user_id = $1",
            a.user
        )
        .await,
        1
    );

    let after = OffsetDateTime::now_utc() + time::Duration::days(8);
    let r = svc.run_once(after).await.unwrap();
    assert_eq!(r.deletes_completed, 1, "{r:?}");
    assert_eq!(r.events_published, 1);

    // Nothing left: rows, objects, outbox payloads.
    let rep = svc.verify_user_erased(a.user).await.unwrap();
    assert!(rep.is_clean(), "{rep:?}");
    assert!(rep.tables_checked >= 10);
    for sql in [
        "SELECT count(*) FROM users WHERE id = $1",
        "SELECT count(*) FROM attempts WHERE user_id = $1",
        "SELECT count(*) FROM phone_results WHERE user_id = $1",
        "SELECT count(*) FROM consents WHERE user_id = $1",
        "SELECT count(*) FROM event_outbox WHERE payload ->> 'user_id' = $1::text",
    ] {
        assert_eq!(count(&pool, sql, a.user).await, 0, "{sql}");
    }
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM subscriptions WHERE user_id = $1",
            a.user
        )
        .await,
        0
    );
    // billing_events is anonymised, not deleted (replay ledger).
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM billing_events WHERE user_id = $1",
            a.user
        )
        .await,
        0
    );
    let ev = format!("evt_{}", a.user.simple());
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM billing_events WHERE provider_event_id = $1"
        )
        .bind(&ev)
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM attempt_results WHERE attempt_id = $1",
            a.attempt
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM coach_messages WHERE attempt_id = $1",
            a.attempt
        )
        .await,
        0
    );
    for k in [
        format!("{}original", a.prefix),
        format!("{}normalised.wav", a.prefix),
        ex_key,
    ] {
        assert!(blobs.head(&k).await.unwrap().is_none(), "{k} survived");
    }

    // Tombstone: hash only, evidence without identifiers, event sent once.
    let (uid, hash, status, evidence, verification, published): (Option<Uuid>, String, String, Option<serde_json::Value>, Option<serde_json::Value>, bool) =
        sqlx::query_as("SELECT user_id, user_id_hash, status, consent_evidence, verification, event_published_at IS NOT NULL FROM dsar_jobs WHERE id = $1")
            .bind(job.id).fetch_one(&pool).await.unwrap();
    assert_eq!(uid, None);
    assert_eq!(hash, svc.user_hash(a.user));
    assert_eq!(hash.len(), 64);
    assert!(!hash.contains(&a.user.simple().to_string()));
    assert_eq!(status, "completed");
    assert!(published);
    let evidence = evidence.unwrap();
    assert_eq!(evidence.as_array().unwrap().len(), 2);
    assert!(!evidence.to_string().contains(&a.user.to_string()));
    assert!(
        verification.unwrap()["rows_left"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM dsar_jobs WHERE user_id = $1",
            a.user
        )
        .await,
        0
    );
    assert_eq!(
        sink.events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.0 == a.user && e.2 == DsarKind::Delete)
            .count(),
        1
    );

    // Idempotent: another pass changes nothing and the other learner is intact.
    let r = svc.run_once(after).await.unwrap();
    assert_eq!(
        (r.deletes_completed, r.failed, r.events_published),
        (0, 0, 0)
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM attempts WHERE user_id = $1",
            b.user
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM phone_results WHERE user_id = $1",
            b.user
        )
        .await,
        1
    );
    assert!(
        blobs
            .head(&format!("{}original", b.prefix))
            .await
            .unwrap()
            .is_some()
    );

    cleanup(&pool, &[a.user, b.user]).await;
}

#[tokio::test]
async fn cancel_restores_the_account_and_the_worker_skips_it() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let b = seed_user(&pool, blobs.as_ref()).await;
    let svc = service(&pool, blobs.clone());
    let job = svc.request_delete(a.user).await.unwrap();
    // Not the owner: not found; wrong state is a conflict.
    assert_eq!(svc.cancel(b.user, job.id).await, Err(DsarError::NotFound));
    let c = svc.cancel(a.user, job.id).await.unwrap();
    assert_eq!(c.status, DsarStatus::Cancelled);
    assert!(matches!(
        svc.cancel(a.user, job.id).await,
        Err(DsarError::InvalidState(_))
    ));
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM users WHERE id = $1 AND deleted_at IS NULL",
            a.user
        )
        .await,
        1
    );
    let r = svc
        .run_once(OffsetDateTime::now_utc() + time::Duration::days(30))
        .await
        .unwrap();
    assert_eq!(r.deletes_completed, 0);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM attempts WHERE user_id = $1",
            a.user
        )
        .await,
        1
    );
    // A new request is possible again.
    assert!(svc.request_delete(a.user).await.is_ok());
    cleanup(&pool, &[a.user, b.user]).await;
}

#[tokio::test]
async fn failed_delete_is_retried_with_backoff_and_then_completes() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let inner = mem();
    let flaky = Arc::new(FlakyBlobs {
        inner: inner.clone(),
        fail_deletes: 1.into(),
    });
    let a = seed_user(&pool, inner.as_ref()).await;
    let svc = service(&pool, flaky.clone());
    let job = svc.request_delete(a.user).await.unwrap();
    let t = OffsetDateTime::now_utc() + time::Duration::days(8);
    let r = svc.run_once(t).await.unwrap();
    assert_eq!((r.failed, r.deletes_completed), (1, 0));
    // Nothing was removed from the database: the rows go in one transaction after the objects.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM attempts WHERE user_id = $1",
            a.user
        )
        .await,
        1
    );
    assert_eq!(
        svc.get(a.user, job.id).await.unwrap().status,
        DsarStatus::Failed
    );
    // Backoff: too early, nothing happens.
    let r = svc.run_once(t + time::Duration::seconds(10)).await.unwrap();
    assert_eq!((r.failed, r.deletes_completed), (0, 0));
    let r = svc.run_once(t + time::Duration::minutes(30)).await.unwrap();
    assert_eq!(r.deletes_completed, 1, "{r:?}");
    assert!(svc.verify_user_erased(a.user).await.unwrap().is_clean());
    assert!(
        inner
            .head(&format!("{}original", a.prefix))
            .await
            .unwrap()
            .is_none()
    );
    cleanup(&pool, &[a.user]).await;
}

#[tokio::test]
async fn partially_applied_delete_resumes() {
    // Simulates a crash after the objects and some rows are gone.
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let svc = service(&pool, blobs.clone());
    svc.request_delete(a.user).await.unwrap();
    blobs
        .delete(&format!("{}original", a.prefix))
        .await
        .unwrap();
    sqlx::query("DELETE FROM phone_results WHERE user_id = $1")
        .bind(a.user)
        .execute(&pool)
        .await
        .unwrap();
    let r = svc
        .run_once(OffsetDateTime::now_utc() + time::Duration::days(8))
        .await
        .unwrap();
    assert_eq!(r.deletes_completed, 1, "{r:?}");
    assert!(svc.verify_user_erased(a.user).await.unwrap().is_clean());
    cleanup(&pool, &[a.user]).await;
}

#[tokio::test]
async fn two_workers_do_not_run_one_job_twice() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let svc = service(&pool, blobs.clone());
    svc.request_delete(a.user).await.unwrap();
    let t = OffsetDateTime::now_utc() + time::Duration::days(8);
    let (s1, s2) = (svc.clone(), svc.clone());
    let (r1, r2) = tokio::join!(s1.run_once(t), s2.run_once(t));
    let (r1, r2) = (r1.unwrap(), r2.unwrap());
    assert_eq!(
        r1.deletes_completed + r2.deletes_completed,
        1,
        "{r1:?} {r2:?}"
    );
    assert_eq!(r1.failed + r2.failed, 0);
    cleanup(&pool, &[a.user]).await;
}

#[tokio::test]
async fn completion_event_is_retried_and_user_id_scrubbed_only_after_delivery() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let sink = Arc::new(RecordingSink::default());
    sink.fail_next.store(true, Ordering::SeqCst);
    let svc = service(&pool, blobs.clone()).with_sink(sink.clone());
    let job = svc.request_delete(a.user).await.unwrap();
    let t = OffsetDateTime::now_utc() + time::Duration::days(8);
    let r = svc.run_once(t).await.unwrap();
    assert_eq!((r.deletes_completed, r.events_published), (1, 0));
    // Data is gone but the id is kept so the event can still be sent.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM dsar_jobs WHERE user_id = $1",
            a.user
        )
        .await,
        1
    );
    assert!(sink.events.lock().unwrap().is_empty());
    let r = svc.run_once(t).await.unwrap();
    assert_eq!(r.events_published, 1);
    assert_eq!(
        sink.events.lock().unwrap().as_slice(),
        &[(a.user, job.id, DsarKind::Delete)]
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM dsar_jobs WHERE user_id = $1",
            a.user
        )
        .await,
        0
    );
    cleanup(&pool, &[a.user]).await;
}

#[tokio::test]
async fn requests_for_unknown_users_are_not_found() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let svc = service(&pool, mem());
    let ghost = Uuid::new_v4();
    assert_eq!(svc.request_export(ghost).await, Err(DsarError::NotFound));
    assert_eq!(svc.request_delete(ghost).await, Err(DsarError::NotFound));
}

struct RecordingEraser(std::sync::Mutex<Vec<(Uuid, Vec<String>)>>);

#[async_trait::async_trait]
impl clearspeak_dsar::ProviderEraser for RecordingEraser {
    async fn erase(&self, u: Uuid, ids: &[String]) -> Result<(), DsarError> {
        self.0.lock().unwrap().push((u, ids.to_vec()));
        Ok(())
    }
}

#[tokio::test]
async fn payment_provider_is_told_to_erase_the_customer_before_rows_go() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let eraser = Arc::new(RecordingEraser(Default::default()));
    let svc = service(&pool, blobs.clone()).with_provider_eraser(eraser.clone());
    svc.request_delete(a.user).await.unwrap();
    svc.run_once(OffsetDateTime::now_utc() + time::Duration::days(8))
        .await
        .unwrap();
    let calls = eraser.0.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, a.user);
    assert_eq!(calls[0].1, vec![format!("cus_{}", a.user.simple())]);
    cleanup(&pool, &[a.user]).await;
}

#[tokio::test]
async fn cancel_fails_cleanly_if_the_email_was_registered_again() {
    let pool = pool().await;
    let _g = exclusive(&pool).await;
    let blobs = mem();
    let a = seed_user(&pool, blobs.as_ref()).await;
    let svc = service(&pool, blobs.clone());
    let job = svc.request_delete(a.user).await.unwrap();
    sqlx::query("INSERT INTO users (email) VALUES ($1)")
        .bind(&a.email)
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        svc.cancel(a.user, job.id).await,
        Err(DsarError::InvalidState(_))
    ));
    // The job is still scheduled and the transaction rolled back.
    assert_eq!(
        svc.get(a.user, job.id).await.unwrap().status,
        DsarStatus::Scheduled
    );
    sqlx::query("DELETE FROM users WHERE email = $1 AND deleted_at IS NULL")
        .bind(&a.email)
        .execute(&pool)
        .await
        .unwrap();
    cleanup(&pool, &[a.user]).await;
}
