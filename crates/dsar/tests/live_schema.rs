//! The coverage check from the Phase 3 plan (interface 12): every table in the live
//! schema that holds learner data is in `EXPORT_TABLES` and `DELETE_ORDER`.
//!
//! The database is migrated with every file in `crates/store/migrations`, so once the
//! Phase 3 branches are merged this test covers their tables as well.
#![allow(missing_docs)]

mod common;

use clearspeak_dsar::{
    ANONYMISE_TABLES, DELETE_ORDER, EXPORT_EXEMPT, EXPORT_TABLES, PAYLOAD_TABLES,
};

#[tokio::test]
async fn every_learner_table_is_exported_and_deleted() {
    let pool = common::pool().await;
    // Tables with a user_id / attempt_id / conversation_id column, or an FK to users, attempts, conversations.
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT t FROM (
           SELECT table_name::text AS t FROM information_schema.columns
            WHERE table_schema = current_schema()
              AND column_name IN ('user_id', 'attempt_id', 'conversation_id')
           UNION
           SELECT c.conrelid::regclass::text FROM pg_constraint c
            WHERE c.contype = 'f' AND c.connamespace = current_schema()::regnamespace
              AND c.confrelid::regclass::text IN ('users', 'attempts', 'conversations')
         ) x ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(tables.len() >= 15, "schema looks empty: {tables:?}");
    let mut problems = Vec::new();
    for t in &tables {
        let exempt = EXPORT_EXEMPT.iter().any(|(e, _)| e == t);
        if !exempt && !EXPORT_TABLES.contains(&t.as_str()) {
            problems.push(format!("{t}: not in EXPORT_TABLES (and not exempt)"));
        }
        if t != "dsar_jobs"
            && !ANONYMISE_TABLES.contains(&t.as_str())
            && !DELETE_ORDER.contains(&t.as_str())
        {
            problems.push(format!("{t}: not in DELETE_ORDER"));
        }
    }
    assert!(
        problems.is_empty(),
        "learner tables not covered by clearspeak_dsar:\n  {}",
        problems.join("\n  ")
    );

    // Tables holding a user id only inside JSON must be listed in PAYLOAD_TABLES.
    assert!(PAYLOAD_TABLES.contains(&"event_outbox"));

    // Children are deleted before parents.
    let pos = |t: &str| DELETE_ORDER.iter().position(|x| *x == t);
    for (child, parent) in [
        ("phone_results", "attempts"),
        ("attempt_results", "attempts"),
        ("coach_messages", "attempts"),
        ("attempt_prosody", "attempts"),
        ("skill_evidence", "attempts"),
        ("attempts", "users"),
        ("consents", "users"),
        ("conversation_turns", "conversations"),
        ("attempts", "sessions"),
    ] {
        if let (Some(c), Some(p)) = (pos(child), pos(parent)) {
            // attempts -> sessions is the one reverse FK (attempts.session_id): either order works.
            if (child, parent) != ("attempts", "sessions") {
                assert!(c < p, "{child} must be deleted before {parent}");
            }
        }
    }
}

#[tokio::test]
async fn dsar_jobs_has_no_foreign_key_to_users() {
    let pool = common::pool().await;
    let n: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint WHERE contype = 'f' AND conrelid = 'dsar_jobs'::regclass",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(n, 0, "the erasure record must outlive the user row");
}
