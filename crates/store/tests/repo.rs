//! Repository integration tests against Postgres (`DATABASE_URL`; one database per test).

use clearspeak_store::repo::attempts::{self, NewAttempt, TransitionData};
use clearspeak_store::repo::{auth_sessions, consents, idempotency, oauth, users};
use clearspeak_store::{PgPool, StoreError};
use time::OffsetDateTime;
use uuid::Uuid;

async fn user(pool: &PgPool, email: &str) -> Uuid {
    let u = users::insert(
        pool,
        &users::NewUser {
            email,
            password_hash: None,
            country_code: Some("JP"),
            age_confirmed: true,
            email_verified: false,
        },
    )
    .await
    .unwrap();
    users::insert_profile(
        pool,
        u.id,
        &users::ProfileRow {
            display_name: None,
            l1: Some("ja".into()),
            target_accent: "us".into(),
            level: None,
            goals: vec![],
            ui_locale: "ja".into(),
            time_zone: None,
            notify_weekly_report_email: false,
            scoring_strictness: "clear".into(),
        },
    )
    .await
    .unwrap();
    u.id
}

async fn item(pool: &PgPool) -> Uuid {
    let (id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO items (content_id, kind, text, level) VALUES ('w-0001', 'word', 'think', 'A1') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn users_are_unique_per_email_case_insensitively(pool: PgPool) {
    user(&pool, "Ann@Example.com").await;
    let err = users::insert(
        &pool,
        &users::NewUser {
            email: "ann@example.com",
            password_hash: None,
            country_code: None,
            age_confirmed: false,
            email_verified: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, StoreError::UniqueViolation(c) if c == "users_email_live_key"));
    assert!(
        users::find_live_by_email(&pool, "ANN@example.COM")
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn attempt_transitions_are_compare_and_set(pool: PgPool) {
    let u = user(&pool, "a@example.com").await;
    let i = item(&pool).await;
    let id = Uuid::new_v4();
    let prefix = format!("audio/{u}/{id}/");
    let a = attempts::insert(
        &pool,
        &NewAttempt {
            id,
            user_id: u,
            item_id: i,
            session_id: None,
            audio_key: &prefix,
            audio_mime: "audio/webm",
            audio_retain_until: OffsetDateTime::now_utc(),
            task: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(a.status, "created");
    let d = TransitionData {
        audio_duration_ms: Some(1200),
        ..Default::default()
    };
    let up = attempts::transition(&pool, id, "created", "uploaded", &d)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(up.audio_duration_ms, Some(1200));
    // A second identical step finds the attempt no longer in `created`.
    assert!(
        attempts::transition(&pool, id, "created", "uploaded", &d)
            .await
            .unwrap()
            .is_none()
    );
    attempts::transition(&pool, id, "uploaded", "scoring", &TransitionData::default())
        .await
        .unwrap()
        .unwrap();
    // `failed` needs a failure code (table CHECK), so a bare step is rejected by Postgres.
    assert!(
        attempts::transition(&pool, id, "scoring", "failed", &TransitionData::default())
            .await
            .is_err()
    );
    let f = TransitionData {
        failure_code: Some("scoring_timeout"),
        ..Default::default()
    };
    let failed = attempts::transition(&pool, id, "scoring", "failed", &f)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(failed.failure_code.as_deref(), Some("scoring_timeout"));
    assert!(
        attempts::get_owned(&pool, id, Uuid::new_v4())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(attempts::counts_for_user(&pool, u).await.unwrap(), (1, 1));
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn consents_keep_one_active_grant_and_history(pool: PgPool) {
    let u = user(&pool, "c@example.com").await;
    consents::insert_grant(&pool, u, "model_training", "v1", "web")
        .await
        .unwrap();
    // The partial unique index forbids two active grants.
    assert!(
        consents::insert_grant(&pool, u, "model_training", "v2", "web")
            .await
            .is_err()
    );
    let old = consents::revoke_active(&pool, u, "model_training")
        .await
        .unwrap()
        .unwrap();
    assert!(old.revoked_at.is_some());
    assert!(
        consents::revoke_active(&pool, u, "model_training")
            .await
            .unwrap()
            .is_none()
    );
    consents::insert_grant(&pool, u, "model_training", "v2", "web")
        .await
        .unwrap();
    let rows = consents::list_for_user(&pool, u).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        consents::active(&pool, u, "model_training")
            .await
            .unwrap()
            .unwrap()
            .policy_version,
        "v2"
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn sessions_expire_and_revoke(pool: PgPool) {
    let u = user(&pool, "s@example.com").await;
    let (tok, csrf) = ([1u8; 32], [2u8; 32]);
    let id = auth_sessions::insert(
        &pool,
        u,
        &tok,
        &csrf,
        OffsetDateTime::now_utc() + time::Duration::hours(1),
    )
    .await
    .unwrap();
    assert_eq!(
        auth_sessions::find_live(&pool, &tok)
            .await
            .unwrap()
            .unwrap()
            .id,
        id
    );
    auth_sessions::set_expiry(
        &pool,
        id,
        OffsetDateTime::now_utc() - time::Duration::seconds(1),
    )
    .await
    .unwrap();
    assert!(
        auth_sessions::find_live(&pool, &tok)
            .await
            .unwrap()
            .is_none()
    );
    let tok2 = [3u8; 32];
    auth_sessions::insert(
        &pool,
        u,
        &tok2,
        &csrf,
        OffsetDateTime::now_utc() + time::Duration::hours(1),
    )
    .await
    .unwrap();
    assert!(auth_sessions::revoke_by_token(&pool, &tok2).await.unwrap());
    assert!(!auth_sessions::revoke_by_token(&pool, &tok2).await.unwrap());
    assert!(
        auth_sessions::find_live(&pool, &tok2)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn idempotency_and_oauth_state_are_single_use(pool: PgPool) {
    let u = user(&pool, "i@example.com").await;
    let (h, a) = ([9u8; 32], Uuid::new_v4());
    assert!(
        idempotency::reserve(&pool, u, "key-123456", &h, a, 24)
            .await
            .unwrap()
    );
    assert!(
        !idempotency::reserve(&pool, u, "key-123456", &h, Uuid::new_v4(), 24)
            .await
            .unwrap()
    );
    let row = idempotency::get(&pool, u, "key-123456")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.attempt_id, a);
    assert!(row.response_status.is_none());
    idempotency::complete(
        &pool,
        u,
        "key-123456",
        201,
        &serde_json::json!({"ok": true}),
    )
    .await
    .unwrap();
    assert_eq!(
        idempotency::get(&pool, u, "key-123456")
            .await
            .unwrap()
            .unwrap()
            .response_status,
        Some(201)
    );

    let st = oauth::LoginStateRow {
        provider: "google".into(),
        pkce_verifier: "v".repeat(43),
        nonce: "n".repeat(43),
        return_to: "/".into(),
    };
    oauth::insert_state(
        &pool,
        &[5u8; 32],
        &st,
        OffsetDateTime::now_utc() + time::Duration::minutes(10),
    )
    .await
    .unwrap();
    assert!(
        oauth::take_state(&pool, &[5u8; 32])
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        oauth::take_state(&pool, &[5u8; 32])
            .await
            .unwrap()
            .is_none()
    );
    oauth::insert_identity(&pool, u, "google", "sub-1")
        .await
        .unwrap();
    assert_eq!(
        oauth::find_identity(&pool, "google", "sub-1")
            .await
            .unwrap(),
        Some(u)
    );
    assert!(
        oauth::insert_identity(&pool, u, "google", "sub-1")
            .await
            .is_err()
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn outbox_claims_skip_locked_rows_and_consumers_dedupe(pool: PgPool) {
    use clearspeak_store::repo::outbox;
    let payload = serde_json::json!({"subject": "attempt.scored", "data": {}});
    assert!(
        outbox::enqueue(&pool, "k1", "attempt.scored", &payload)
            .await
            .unwrap()
    );
    assert!(
        !outbox::enqueue(&pool, "k1", "attempt.scored", &payload)
            .await
            .unwrap()
    );
    assert!(
        outbox::enqueue(&pool, "k2", "attempt.scored", &payload)
            .await
            .unwrap()
    );
    // Two relays: the second sees no rows while the first holds them.
    let mut a = pool.begin().await.unwrap();
    let rows = outbox::claim(&mut a, 10).await.unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| r.dedupe_key.as_str())
            .collect::<Vec<_>>(),
        ["k1", "k2"]
    );
    let mut b = pool.begin().await.unwrap();
    assert!(outbox::claim(&mut b, 10).await.unwrap().is_empty());
    b.commit().await.unwrap();
    outbox::mark_published(&mut *a, &[rows[0].id])
        .await
        .unwrap();
    outbox::mark_failed(&mut *a, rows[1].id, "nats down")
        .await
        .unwrap();
    a.commit().await.unwrap();
    assert_eq!(outbox::pending(&pool).await.unwrap(), 1);
    // A bad subject is refused by the schema.
    assert!(
        outbox::enqueue(&pool, "k3", "nope", &payload)
            .await
            .is_err()
    );

    assert!(
        outbox::mark_processed(&pool, "engine-learner", "k1")
            .await
            .unwrap()
    );
    assert!(
        !outbox::mark_processed(&pool, "engine-learner", "k1")
            .await
            .unwrap()
    );
    assert!(
        outbox::mark_processed(&pool, "analytics-sink", "k1")
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn sessions_one_active_per_kind_and_time_zones(pool: PgPool) {
    use clearspeak_store::repo::{activity, sessions};
    let uid = user(&pool, "s@example.com").await;
    let plan = serde_json::json!({"status": "active", "ended_at": null});
    let now = OffsetDateTime::now_utc();
    let new = |kind: &'static str| sessions::NewSession {
        id: Uuid::new_v4(),
        user_id: uid,
        kind,
        plan: &plan,
        current_choice: None,
        learner_before: None,
        started_at: now,
    };
    sessions::insert(&pool, &new("practice")).await.unwrap();
    sessions::insert(&pool, &new("placement")).await.unwrap();
    assert!(matches!(
        sessions::insert(&pool, &new("review")).await,
        Err(StoreError::UniqueViolation(_))
    ));
    assert_eq!(
        sessions::abandon_active(&pool, uid, false, now)
            .await
            .unwrap(),
        1
    );
    let s = sessions::insert(&pool, &new("review")).await.unwrap();
    assert_eq!(sessions::active_id(&pool, uid).await.unwrap(), Some(s.id));
    let (st, p): (String, serde_json::Value) =
        sqlx::query_as("SELECT status, plan FROM sessions WHERE status = 'abandoned'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(st, "abandoned");
    assert_eq!(p["status"], "abandoned");
    let ended = p["ended_at"].as_str().unwrap();
    assert!(OffsetDateTime::parse(ended, &time::format_description::well_known::Rfc3339).is_ok());

    assert!(activity::tz_known(&pool, "Asia/Tokyo").await.unwrap());
    assert!(!activity::tz_known(&pool, "Mars/Olympus").await.unwrap());
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn phone_levels_feed_native_counts_and_accented_history(pool: PgPool) {
    use clearspeak_store::repo::{learner, lessons};
    let u = user(&pool, "lv@example.com").await;
    let i = item(&pool).await;
    // No levelled rows yet: the pre-5A mastery rule stays.
    assert!(
        learner::native_item_counts(&pool, u, 0.5)
            .await
            .unwrap()
            .is_none()
    );

    let id = Uuid::new_v4();
    attempts::insert(
        &pool,
        &NewAttempt {
            id,
            user_id: u,
            item_id: i,
            session_id: None,
            audio_key: "audio/x/",
            audio_mime: "audio/webm",
            audio_retain_until: OffsetDateTime::now_utc(),
            task: None,
        },
    )
    .await
    .unwrap();
    sqlx::query("UPDATE attempts SET status = 'scored', scored_at = now() WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO attempt_results (attempt_id, result, overall_score, model_version, utterance_status)
         VALUES ($1, jsonb_build_object('attempt_id', $1::text, 'overall_0_100', 70, 'model_version', 'm'), 70, 'm', 'matched')",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    for (idx, ph, level, conf) in [
        (0i16, "TH", Some("native"), 0.9f32),
        (1, "S", Some("accented"), 0.9),
        (2, "R", Some("accented"), 0.2),
        (3, "L", None, 0.9),
    ] {
        sqlx::query(
            "INSERT INTO phone_results (attempt_id, user_id, skill_id, word_index, phone_index, expected,
                                        score, gop, confidence, level, p_accented, p_wrong)
             VALUES ($1, $2, 'phone:' || $3, 0, $4, $3, 80, -1.0, $5, $6, 0.4, 0.1)",
        )
        .bind(id)
        .bind(u)
        .bind(ph)
        .bind(idx)
        .bind(conf)
        .bind(level)
        .execute(&pool)
        .await
        .unwrap();
    }
    let counts = learner::native_item_counts(&pool, u, 0.5)
        .await
        .unwrap()
        .unwrap();
    let get = |s: &str| counts.iter().find(|(k, _)| k == s).map(|(_, n)| *n);
    assert_eq!(get("phone:TH"), Some(1));
    assert_eq!(get("phone:S"), Some(0));
    assert_eq!(get("phone:L"), None, "null level rows are pre-5A");

    let h = lessons::word_history(&pool, u, 0.5, 10).await.unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].accented, ["S"], "only the confident accented phone");
    assert!(h[0].errors.is_empty());
}

/// A scored take with this score, `ago` days back (to make separate practice days).
async fn scored_take(pool: &PgPool, user: Uuid, item: Uuid, score: i16, ago_days: i32) {
    let id = Uuid::new_v4();
    attempts::insert(
        pool,
        &NewAttempt {
            id,
            user_id: user,
            item_id: item,
            session_id: None,
            audio_key: &format!("audio/{user}/{id}/"),
            audio_mime: "audio/webm",
            audio_retain_until: OffsetDateTime::now_utc(),
            task: None,
        },
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE attempts SET status = 'scored', scored_at = now() - make_interval(days => $2) WHERE id = $1",
    )
    .bind(id)
    .bind(ago_days)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO attempt_results (attempt_id, result, overall_score, model_version, utterance_status)
         VALUES ($1, jsonb_build_object('attempt_id', $1::text, 'overall_0_100', $2::int, 'model_version', 'm'), $2, 'm', 'matched')",
    )
    .bind(id)
    .bind(score)
    .execute(pool)
    .await
    .unwrap();
}

/// A take scored 0 is not practice: Progress, Today, reminders and the lesson summary all
/// see the same days, the same rule as completing a lesson.
#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn zero_score_takes_do_not_count_as_practice(pool: PgPool) {
    use clearspeak_store::repo::{activity, lessons};
    let u = user(&pool, "streak@example.com").await;
    let i = item(&pool).await;
    // Today: only a 0-score take. Yesterday: a real take. Two days ago: a 0 and a 40.
    scored_take(&pool, u, i, 0, 0).await;
    scored_take(&pool, u, i, 55, 1).await;
    scored_take(&pool, u, i, 0, 2).await;
    scored_take(&pool, u, i, 40, 2).await;

    let days = activity::practice_days(&pool, u, "UTC").await.unwrap();
    assert_eq!(days.len(), 2, "{days:?}");
    let (today, d, n) = activity::streak_inputs(&pool, u, "UTC").await.unwrap();
    assert_eq!(d, days);
    assert_eq!(n, vec![1, 1]);
    assert!(
        !d.contains(&today),
        "a 0-score take today is not a practice day"
    );

    let (_, today2, d2, n2, d3, _) =
        lessons::streak_inputs_around_session(&pool, u, Uuid::new_v4())
            .await
            .unwrap();
    assert_eq!((today2, d2.clone(), n2), (today, days, vec![1, 1]));
    assert_eq!(d3, d2);

    // The per-day activity (Progress week strip) agrees.
    let per_day = activity::days(&pool, u, "UTC", 7).await.unwrap();
    assert_eq!(per_day.len(), 2, "{per_day:?}");
    assert!(per_day.iter().all(|(_, n, _)| *n == 1));

    // The weekly average score leaves out 0-score takes: (55 + 40) / 2, not (0+55+0+40) / 4.
    let (_, _, avg) = activity::week_numbers(&pool, u, "UTC").await.unwrap();
    assert_eq!(avg, Some(47.5));
}
