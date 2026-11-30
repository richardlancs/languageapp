//! P1-BE-1: register, login, logout, sessions, CSRF, GET/PATCH /v1/me, consents.

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use clearspeak_core::Limiters;
use clearspeak_events::Event;
use common::{Opts, POLICY, app, contract, register_body};
use serde_json::json;
use sqlx::PgPool;
use time::OffsetDateTime;

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn register_login_me_logout_follow_the_contract(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let r = t
        .json(
            Method::POST,
            "/v1/auth/register",
            None,
            register_body("ann@example.com"),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    contract().assert_schema("AuthSession", &r.body);
    let cookies = r.set_cookies();
    let session_cookie = cookies
        .iter()
        .find(|c| c.starts_with("cs_session="))
        .unwrap();
    for attr in ["HttpOnly", "SameSite=Lax", "Secure", "Path=/"] {
        assert!(session_cookie.contains(attr), "{session_cookie}");
    }
    let csrf_cookie = cookies.iter().find(|c| c.starts_with("cs_csrf=")).unwrap();
    assert!(!csrf_cookie.contains("HttpOnly"));
    assert_eq!(r.body["user"]["consents"].as_array().unwrap().len(), 6);
    assert_eq!(r.body["user"]["consents"][5]["type"], "analytics");
    assert_eq!(r.body["user"]["consents"][4]["granted"], false);

    // Only a hash of the token is stored.
    let token = r.body["token"].as_str().unwrap().to_owned();
    let (stored,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM auth_sessions WHERE encode(token_hash, 'escape') = $1",
    )
    .bind(&token)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, 0);
    let (hash,): (String,) = sqlx::query_as("SELECT password_hash FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(hash.starts_with("$argon2id$"));

    let s = common::Session {
        token,
        csrf: r.cookie("cs_csrf").unwrap(),
        user_id: uuid::Uuid::nil(),
    };
    let me = t.get("/v1/me", &s).await;
    assert_eq!(me.status, StatusCode::OK);
    contract().assert_schema("Me", &me.body);
    assert_eq!(me.body["email"], "ann@example.com");
    assert_eq!(me.body["age_confirmed"], true);

    let login = t
        .json(
            Method::POST,
            "/v1/auth/login",
            None,
            json!({"email": "ANN@example.com", "password": "correct-horse-battery-staple"}),
        )
        .await;
    assert_eq!(login.status, StatusCode::OK, "{:#}", login.body);
    contract().assert_schema("AuthSession", &login.body);

    t.json(
        Method::POST,
        "/v1/auth/login",
        None,
        json!({"email": "ann@example.com", "password": "wrong-password-123"}),
    )
    .await
    .assert_problem(401, "invalid_credentials");
    t.json(
        Method::POST,
        "/v1/auth/login",
        None,
        json!({"email": "nobody@example.com", "password": "whatever-long"}),
    )
    .await
    .assert_problem(401, "invalid_credentials");

    // Logout revokes the token; it is idempotent.
    let req = |tok: &str| {
        Request::builder()
            .method(Method::POST)
            .uri("/v1/auth/logout")
            .header(header::AUTHORIZATION, format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap()
    };
    let out = t.send(req(&s.token)).await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    assert!(
        out.set_cookies()
            .iter()
            .any(|c| c.starts_with("cs_session=;") && c.contains("Max-Age=0"))
    );
    assert_eq!(t.send(req(&s.token)).await.status, StatusCode::NO_CONTENT);
    t.get("/v1/me", &s)
        .await
        .assert_problem(401, "unauthenticated");
    t.send(
        Request::builder()
            .method(Method::POST)
            .uri("/v1/auth/logout")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .assert_problem(401, "unauthenticated");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn register_rejects_bad_input(pool: PgPool) {
    let t = app(pool, Opts::default());
    let mut weak = register_body("a@example.com");
    weak["password"] = json!("short");
    let r = t.json(Method::POST, "/v1/auth/register", None, weak).await;
    r.assert_problem(422, "validation_failed");
    assert_eq!(r.body["errors"][0]["pointer"], "/password");
    assert_eq!(r.body["errors"][0]["code"], "too_short");

    let mut no_audio = register_body("a@example.com");
    no_audio["consents"] = json!([
        { "type": "terms_of_service", "policy_version": POLICY, "granted": true },
        { "type": "privacy_policy", "policy_version": POLICY, "granted": true },
        { "type": "audio_processing", "policy_version": POLICY, "granted": false }
    ]);
    t.json(Method::POST, "/v1/auth/register", None, no_audio)
        .await
        .assert_problem(422, "validation_failed");

    let mut minor = register_body("a@example.com");
    minor["age_confirmed"] = json!(false);
    let r = t.json(Method::POST, "/v1/auth/register", None, minor).await;
    r.assert_problem(422, "validation_failed");
    assert_eq!(r.body["errors"][0]["pointer"], "/age_confirmed");

    let mut bad_type = register_body("a@example.com");
    bad_type["consents"][0]["type"] = json!("marketing");
    t.json(Method::POST, "/v1/auth/register", None, bad_type)
        .await
        .assert_problem(422, "validation_failed");

    let raw = Request::builder()
        .method(Method::POST)
        .uri("/v1/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    t.send(raw).await.assert_problem(400, "bad_request");
    let text = Request::builder()
        .method(Method::POST)
        .uri("/v1/auth/register")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from("{}"))
        .unwrap();
    t.send(text)
        .await
        .assert_problem(415, "unsupported_media_type");

    t.register("dup@example.com").await;
    t.json(
        Method::POST,
        "/v1/auth/register",
        None,
        register_body("DUP@example.com"),
    )
    .await
    .assert_problem(409, "email_taken");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn expired_sessions_are_rejected(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("exp@example.com").await;
    assert_eq!(t.get("/v1/me", &s).await.status, StatusCode::OK);
    let (id,): (uuid::Uuid,) = sqlx::query_as("SELECT id FROM auth_sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    clearspeak_store::repo::auth_sessions::set_expiry(
        &pool,
        id,
        OffsetDateTime::now_utc() - time::Duration::seconds(1),
    )
    .await
    .unwrap();
    t.get("/v1/me", &s)
        .await
        .assert_problem(401, "unauthenticated");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn cookie_auth_requires_csrf_on_unsafe_methods(pool: PgPool) {
    let t = app(pool, Opts::default());
    let s = t.register("csrf@example.com").await;
    let cookie = |csrf: &str| format!("cs_session={}; cs_csrf={csrf}", s.token);
    let get = Request::builder()
        .uri("/v1/me")
        .header(header::COOKIE, cookie(&s.csrf))
        .body(Body::empty())
        .unwrap();
    assert_eq!(t.send(get).await.status, StatusCode::OK);

    let patch = |csrf_cookie: &str, header_val: Option<&str>| {
        let mut b = Request::builder()
            .method(Method::PATCH)
            .uri("/v1/me")
            .header(header::CONTENT_TYPE, "application/merge-patch+json")
            .header(header::COOKIE, cookie(csrf_cookie));
        if let Some(h) = header_val {
            b = b.header("x-csrf-token", h);
        }
        b.body(Body::from(r#"{"target_accent":"uk"}"#)).unwrap()
    };
    t.send(patch(&s.csrf, None))
        .await
        .assert_problem(403, "forbidden");
    // A forged pair that matches each other but not the session.
    t.send(patch("forged-token-value", Some("forged-token-value")))
        .await
        .assert_problem(403, "forbidden");
    let ok = t.send(patch(&s.csrf, Some(&s.csrf))).await;
    assert_eq!(ok.status, StatusCode::OK, "{:#}", ok.body);
    assert_eq!(ok.body["target_accent"], "uk");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn login_is_rate_limited_per_account(pool: PgPool) {
    let t = app(
        pool,
        Opts {
            limiters: Limiters::default(),
            phase3: Default::default(),
            ..Opts::default()
        },
    );
    t.register("rl@example.com").await;
    let wrong = json!({"email": "rl@example.com", "password": "not-the-password"});
    for _ in 0..10 {
        t.json(Method::POST, "/v1/auth/login", None, wrong.clone())
            .await
            .assert_problem(401, "invalid_credentials");
    }
    let r = t.json(Method::POST, "/v1/auth/login", None, wrong).await;
    r.assert_problem(429, "rate_limited");
    let retry: u64 = r
        .headers
        .get(header::RETRY_AFTER)
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(retry >= 1);
    // Even the right password is refused while locked.
    t.json(
        Method::POST,
        "/v1/auth/login",
        None,
        json!({"email": "rl@example.com", "password": "correct-horse-battery-staple"}),
    )
    .await
    .assert_problem(429, "rate_limited");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn patch_me_updates_profile_and_versioned_consents(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("me@example.com").await;
    let patch = |body: serde_json::Value| {
        Request::builder()
            .method(Method::PATCH)
            .uri("/v1/me")
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .header(header::CONTENT_TYPE, "application/merge-patch+json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let r = t
        .send(patch(json!({
            "target_accent": "uk", "goals": ["work_meetings"], "level": "B1", "display_name": null, "country_code": null,
            "consents": [{ "type": "model_training", "policy_version": POLICY, "granted": true }]
        })))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    contract().assert_schema("Me", &r.body);
    assert_eq!(r.body["target_accent"], "uk");
    assert_eq!(r.body["goals"], json!(["work_meetings"]));
    assert_eq!(r.body["display_name"], serde_json::Value::Null);
    assert_eq!(r.body["country_code"], serde_json::Value::Null);
    assert_eq!(r.body["consents"][4]["granted"], true);

    // Same version again: no new record. New version: old revoked, new active.
    t.send(patch(json!({"consents": [{ "type": "model_training", "policy_version": POLICY, "granted": true }]}))).await;
    let rows = || async {
        let (n,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM consents WHERE consent_type = 'model_training'")
                .fetch_one(&pool)
                .await
                .unwrap();
        n
    };
    assert_eq!(rows().await, 1);
    let r = t.send(patch(json!({"consents": [{ "type": "model_training", "policy_version": "2027-01-01", "granted": true }]}))).await;
    assert_eq!(rows().await, 2);
    assert_eq!(r.body["consents"][4]["policy_version"], "2027-01-01");

    let r = t.send(patch(json!({"consents": [{ "type": "model_training", "policy_version": "2027-01-01", "granted": false }]}))).await;
    assert_eq!(r.body["consents"][4]["granted"], false);
    assert!(r.body["consents"][4]["revoked_at"].is_string());
    contract().assert_schema("Me", &r.body);
    let revoked = t
        .events
        .events()
        .into_iter()
        .filter(|e| matches!(e, Event::ConsentRevoked(_)))
        .count();
    assert_eq!(revoked, 2);

    // Append-only at the database level too.
    let err = sqlx::query("UPDATE consents SET policy_version = 'x'")
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("append-only"));

    t.send(patch(json!({"email": "x@example.com"})))
        .await
        .assert_problem(422, "validation_failed");
    t.send(patch(json!({})))
        .await
        .assert_problem(422, "validation_failed");
    t.send(patch(json!({"l1": null})))
        .await
        .assert_problem(422, "validation_failed");
    t.send(patch(json!({"goals": null})))
        .await
        .assert_problem(422, "validation_failed");
    t.send(patch(json!({"age_confirmed": false})))
        .await
        .assert_problem(422, "validation_failed");
    t.send(patch(json!([1])))
        .await
        .assert_problem(400, "bad_request");
    let wrong_ct = Request::builder()
        .method(Method::PATCH)
        .uri("/v1/me")
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from("{}"))
        .unwrap();
    t.send(wrong_ct)
        .await
        .assert_problem(415, "unsupported_media_type");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn unknown_routes_are_problems(pool: PgPool) {
    let t = app(pool, Opts::default());
    let r = t
        .send(
            Request::builder()
                .uri("/v1/nope")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    r.assert_problem(404, "not_found");
    let h = t
        .send(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(h.status, StatusCode::OK);
    assert!(h.headers.get("x-request-id").is_some());
}

#[test]
fn contract_validator_is_not_vacuous() {
    // Single-phone contrasts carry `b: null` (the phone against its absence).
    contract().assert_schema(
        "ItemMeta",
        &json!({"target_phonemes": ["T"], "contrast": {"a": "T", "b": null, "position": "coda"}, "uk_needs_review": false}),
    );
    let bad_me = json!({ "id": "not-a-uuid", "email": "x" });
    assert!(std::panic::catch_unwind(|| contract().assert_schema("Me", &bad_me)).is_err());
    let bad_problem = json!({ "type": "https://clearspeak.app/problems/x", "title": "t", "status": 400,
        "code": "not_a_code", "detail": null, "instance": null, "errors": [] });
    assert!(
        std::panic::catch_unwind(|| contract().assert_schema("Problem", &bad_problem)).is_err()
    );
    let bad_ws = json!({ "type": "attempt.status", "id": "x", "ts": "now", "payload": {} });
    assert!(std::panic::catch_unwind(|| contract().assert_ws(&bad_ws)).is_err());
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn scoring_strictness_defaults_to_clear_and_patches(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("strict@example.com").await;
    let req = |method: Method, body: Option<serde_json::Value>| {
        Request::builder()
            .method(method)
            .uri("/v1/me")
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .header(header::CONTENT_TYPE, "application/merge-patch+json")
            .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
            .unwrap()
    };
    let r = t.send(req(Method::GET, None)).await;
    assert_eq!(r.body["scoring_strictness"], "clear");
    let r = t
        .send(req(
            Method::PATCH,
            Some(json!({"scoring_strictness": "near_native"})),
        ))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    contract().assert_schema("Me", &r.body);
    assert_eq!(r.body["scoring_strictness"], "near_native");
    let r = t.send(req(Method::GET, None)).await;
    assert_eq!(r.body["scoring_strictness"], "near_native");
    t.send(req(
        Method::PATCH,
        Some(json!({"scoring_strictness": "harsh"})),
    ))
    .await
    .assert_problem(422, "validation_failed");
}
