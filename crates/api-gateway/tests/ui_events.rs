//! Dashboard plan P1-5: `POST /v1/events` stores a product event only for learners
//! with an active `analytics` consent, refuses names and properties outside the
//! fixed list, and stores a repeated ID once.

mod common;

use axum::http::{Method, StatusCode};
use common::{Opts, POLICY, app};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

async fn stored(pool: &PgPool, user: Uuid) -> i64 {
    let (n,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM analytics_events WHERE user_id = $1 AND subject LIKE 'ui.%'",
    )
    .bind(user)
    .fetch_one(pool)
    .await
    .unwrap();
    n
}

#[sqlx::test(migrations = "../store/migrations")]
async fn events_are_stored_only_with_analytics_consent(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("events@example.com").await;
    let ev = |id: Uuid| json!({"id": id, "name": "today_view", "props": {"layout": "returning", "tiles": 3}});

    // No analytics consent: accepted, not stored.
    let r = t
        .json(Method::POST, "/v1/events", Some(&s), ev(Uuid::new_v4()))
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(stored(&pool, s.user_id).await, 0);

    // With consent: stored once per ID.
    sqlx::query(
        "INSERT INTO consents (user_id, consent_type, policy_version) VALUES ($1, 'analytics', $2)",
    )
    .bind(s.user_id)
    .bind(POLICY)
    .execute(&pool)
    .await
    .unwrap();
    let id = Uuid::new_v4();
    for _ in 0..2 {
        let r = t.json(Method::POST, "/v1/events", Some(&s), ev(id)).await;
        assert_eq!(r.status, StatusCode::NO_CONTENT);
    }
    assert_eq!(stored(&pool, s.user_id).await, 1);
    let (subject, payload): (String, serde_json::Value) =
        sqlx::query_as("SELECT subject, payload FROM analytics_events WHERE user_id = $1")
            .bind(s.user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(subject, "ui.today_view");
    assert_eq!(payload["props"]["tiles"], 3);

    // Outside the list: refused.
    t.json(
        Method::POST,
        "/v1/events",
        Some(&s),
        json!({"id": Uuid::new_v4(), "name": "free text"}),
    )
    .await
    .assert_problem(422, "validation_failed");
    t.json(
        Method::POST,
        "/v1/events",
        Some(&s),
        json!({"id": Uuid::new_v4(), "name": "today_view", "props": {"a": {"b": 1}}}),
    )
    .await
    .assert_problem(422, "validation_failed");

    // Signed out: 401.
    t.json(Method::POST, "/v1/events", None, ev(Uuid::new_v4()))
        .await
        .assert_problem(401, "unauthenticated");
}
