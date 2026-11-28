//! Integration test: migrate a throwaway database, seed twice, check that the second run changes nothing.
//! Runs only when `SEED_TEST_ADMIN_URL` points at a Postgres server where we may create databases, for example
//! `postgres://richardlan@localhost/postgres`. Otherwise it prints a notice and passes.

use std::path::Path;

use clearspeak_seed::{bank, db};
use sqlx::{Connection, PgConnection, postgres::PgPoolOptions};

fn fake_audio(items: &[bank::BankItem]) -> Vec<bank::AudioEntry> {
    items
        .iter()
        .flat_map(|i| {
            ["us", "uk"].map(|a| bank::AudioEntry {
                content_id: i.content_id.clone(),
                accent: a.to_string(),
                voice: "test:voice".into(),
                file: format!("{a}/{}.wav", i.content_id),
                storage_key: format!("ref/{a}/test/{}.wav", i.content_id),
                mime_type: "audio/wav".into(),
                duration_ms: 1000,
                sample_rate_hz: 16000,
                source: "tts".into(),
            })
        })
        .collect()
}

#[tokio::test]
async fn seeding_is_idempotent() {
    let Ok(admin) = std::env::var("SEED_TEST_ADMIN_URL") else {
        eprintln!("SEED_TEST_ADMIN_URL not set: skipping the database test");
        return;
    };
    let name = format!("cs_seed_test_{}", std::process::id());
    let mut conn = PgConnection::connect(&admin).await.unwrap();
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&mut conn)
        .await
        .unwrap();
    let url = format!("{}/{name}", admin.rsplit_once('/').unwrap().0);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .unwrap();
    let result = async {
        sqlx::migrate!("../store/migrations")
            .run(&pool)
            .await
            .unwrap();
        let items =
            bank::load_bank(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/bank"))
                .unwrap();
        let audio = fake_audio(&items);

        let r1 = db::upsert_items(&pool, &items).await.unwrap();
        assert_eq!((r1.inserted, r1.updated, r1.unchanged), (800, 0, 0));
        let a1 = db::upsert_audio(&pool, &audio).await.unwrap();
        assert_eq!((a1.inserted, a1.updated, a1.unchanged), (1600, 0, 0));

        let before: (i64, String) =
            sqlx::query_as("SELECT count(*), max(updated_at)::text FROM items")
                .fetch_one(&pool)
                .await
                .unwrap();
        let r2 = db::upsert_items(&pool, &items).await.unwrap();
        assert_eq!(
            (r2.inserted, r2.updated, r2.unchanged),
            (0, 0, 800),
            "second run must change nothing"
        );
        let a2 = db::upsert_audio(&pool, &audio).await.unwrap();
        assert_eq!((a2.inserted, a2.updated, a2.unchanged), (0, 0, 1600));
        let after: (i64, String) =
            sqlx::query_as("SELECT count(*), max(updated_at)::text FROM items")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(before, after, "updated_at must not move");
        let (uk, meta): (String, serde_json::Value) = sqlx::query_as(
            "SELECT phones_uk, meta FROM items WHERE kind = 'minimal_pair' ORDER BY content_id LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!uk.is_empty());
        assert!(meta["contrast"]["a"].is_string(), "{meta}");
        assert!(meta["target_phonemes"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(meta["words"][0]["us"].is_string());

        // a changed field is picked up
        let mut changed = items.clone();
        changed[0].level = "C2".into();
        let r3 = db::upsert_items(&pool, &changed).await.unwrap();
        assert_eq!((r3.inserted, r3.updated, r3.unchanged), (0, 1, 799));
        // retiring and reinstating
        let fewer = &items[..799];
        assert_eq!(db::retire_missing(&pool, fewer).await.unwrap(), 1);
        let r4 = db::upsert_items(&pool, &items).await.unwrap();
        assert_eq!(r4.updated, 2, "the changed level and the un-retired row");
        let (n_kind,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM items WHERE kind = 'minimal_pair' AND retired_at IS NULL",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(n_kind, 300);
        assert_eq!(db::prune_audio(&pool, &audio[..10]).await.unwrap(), 1590);
    }
    .await;
    pool.close().await;
    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(&mut conn)
        .await
        .unwrap();
    result
}
