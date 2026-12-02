//! OIDC authorization code + PKCE login against a local fake provider.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use axum::body::Body;
use axum::extract::{Form, State};
use axum::http::{Method, Request, StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use clearspeak_core::oidc::{OidcClient, OidcConfig};
use clearspeak_core::security::{b64url, sha256};
use common::{Opts, Session, app, contract, register_body};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{Value, json};
use sqlx::PgPool;

const CLIENT_ID: &str = "test-client";
const CLIENT_SECRET: &str = "test-secret";

struct Idp {
    base: String,
    pkcs8: Vec<u8>,
    jwk: Value,
    /// code -> (code_challenge, nonce)
    codes: HashMap<String, (String, String)>,
    sub: String,
    email: String,
    nonce_override: Option<String>,
}

type Shared = Arc<Mutex<Idp>>;

async fn discovery(State(s): State<Shared>) -> Json<Value> {
    let base = s.lock().unwrap().base.clone();
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"),
        "jwks_uri": format!("{base}/jwks"),
    }))
}

async fn jwks(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "keys": [s.lock().unwrap().jwk.clone()] }))
}

async fn token(
    State(s): State<Shared>,
    Form(f): Form<HashMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    let mut idp = s.lock().unwrap();
    if f.get("grant_type").map(String::as_str) != Some("authorization_code")
        || f.get("client_id").map(String::as_str) != Some(CLIENT_ID)
        || f.get("client_secret").map(String::as_str) != Some(CLIENT_SECRET)
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let (challenge, nonce) = idp
        .codes
        .remove(f.get("code").ok_or(StatusCode::BAD_REQUEST)?)
        .ok_or(StatusCode::BAD_REQUEST)?;
    let verifier = f.get("code_verifier").ok_or(StatusCode::BAD_REQUEST)?;
    if b64url(&sha256(verifier.as_bytes())) != challenge {
        return Err(StatusCode::BAD_REQUEST);
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let claims = json!({
        "iss": idp.base, "aud": CLIENT_ID, "sub": idp.sub, "email": idp.email, "email_verified": true,
        "nonce": idp.nonce_override.clone().unwrap_or(nonce), "iat": now, "exp": now + 300,
    });
    let mut h = Header::new(Algorithm::ES256);
    h.kid = Some("k1".into());
    let jwt = jsonwebtoken::encode(&h, &claims, &EncodingKey::from_ec_der(&idp.pkcs8)).unwrap();
    Ok(Json(
        json!({ "access_token": "at", "token_type": "Bearer", "expires_in": 300, "id_token": jwt }),
    ))
}

async fn start_idp() -> Shared {
    let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
        .unwrap();
    let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, doc.as_ref()).unwrap();
    let pubkey = kp.public_key().as_ref();
    assert_eq!(pubkey.len(), 65);
    let jwk = json!({ "kty": "EC", "crv": "P-256", "kid": "k1", "alg": "ES256", "use": "sig",
        "x": b64url(&pubkey[1..33]), "y": b64url(&pubkey[33..65]) });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let shared = Arc::new(Mutex::new(Idp {
        base,
        pkcs8: doc.as_ref().to_vec(),
        jwk,
        codes: HashMap::new(),
        sub: "google-sub-123".into(),
        email: "gina@example.com".into(),
        nonce_override: None,
    }));
    let router = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(jwks))
        .route("/token", post(token))
        .with_state(shared.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    shared
}

fn query(url: &str) -> HashMap<String, String> {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

async fn oidc_app(pool: PgPool, idp: &Shared) -> common::TestApp {
    let client = OidcClient::new(OidcConfig {
        provider: "google".into(),
        issuer: idp.lock().unwrap().base.clone(),
        client_id: CLIENT_ID.into(),
        client_secret: Some(CLIENT_SECRET.into()),
        redirect_url: "http://127.0.0.1:8080/v1/auth/oauth/google/callback".into(),
        scopes: "openid email profile".into(),
        apple: None,
        form_post: false,
        native_audiences: Vec::new(),
    })
    .unwrap();
    app(
        pool,
        Opts {
            oidc: HashMap::from([("google".to_owned(), client)]),
            ..Opts::default()
        },
    )
}

fn req_get(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut b = Request::builder().method(Method::GET).uri(uri);
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::empty()).unwrap()
}

/// Run start -> (provider login) -> callback. Returns the callback response.
async fn login(t: &common::TestApp, idp: &Shared, code: &str, send_cookie: bool) -> common::Resp {
    let start = t
        .send(req_get(
            "/v1/auth/oauth/google/start?return_to=/practice",
            None,
        ))
        .await;
    assert_eq!(start.status, StatusCode::FOUND, "{:#}", start.body);
    let loc = start
        .headers
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let q = query(&loc);
    assert!(loc.starts_with(&format!("{}/authorize?", idp.lock().unwrap().base)));
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["client_id"], CLIENT_ID);
    assert_eq!(q["response_type"], "code");
    let state = q["state"].clone();
    assert_eq!(
        start.cookie("cs_oauth_state").as_deref(),
        Some(state.as_str())
    );
    idp.lock().unwrap().codes.insert(
        code.to_owned(),
        (q["code_challenge"].clone(), q["nonce"].clone()),
    );
    let cookie = format!("cs_oauth_state={state}");
    t.send(req_get(
        &format!("/v1/auth/oauth/google/callback?code={code}&state={state}"),
        send_cookie.then_some(cookie.as_str()),
    ))
    .await
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn google_login_creates_links_and_reuses_accounts(pool: PgPool) {
    let idp = start_idp().await;
    let t = oidc_app(pool.clone(), &idp).await;

    let cb = login(&t, &idp, "code-1", true).await;
    assert_eq!(cb.status, StatusCode::FOUND, "{:#}", cb.body);
    assert_eq!(
        cb.headers.get(header::LOCATION).unwrap(),
        "http://localhost:5173/practice"
    );
    let token = cb.cookie("cs_session").expect("session cookie");
    assert!(cb.cookie("cs_csrf").is_some());
    let s = Session {
        token,
        csrf: String::new(),
        user_id: uuid::Uuid::nil(),
    };
    let me = t.get("/v1/me", &s).await;
    assert_eq!(me.status, StatusCode::OK);
    contract().assert_schema("Me", &me.body);
    assert_eq!(me.body["email"], "gina@example.com");
    assert_eq!(me.body["email_verified"], true);
    assert_eq!(me.body["l1"], Value::Null);
    assert_eq!(me.body["age_confirmed"], false);
    let user_id = me.body["id"].clone();

    // New OAuth accounts cannot record until onboarding grants consent.
    let item = common::seed_item(&pool, "w-th-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    t.json(
        Method::POST,
        "/v1/attempts",
        Some(&s),
        json!({"item_id": item, "audio": {"content_type": "audio/webm"}}),
    )
    .await
    .assert_problem(403, "consent_required");

    // Same subject signs in to the same account.
    let again = login(&t, &idp, "code-2", true).await;
    let s2 = Session {
        token: again.cookie("cs_session").unwrap(),
        csrf: String::new(),
        user_id: uuid::Uuid::nil(),
    };
    assert_eq!(t.get("/v1/me", &s2).await.body["id"], user_id);
    let (identities,): (i64,) = sqlx::query_as("SELECT count(*) FROM oauth_identities")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(identities, 1);
}

/// FIX-002 follow-up: a Google account whose deletion is scheduled signs back in to the
/// restricted session of a password login (cancel screen only), and cancelling restores it.
#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn google_account_in_deletion_grace_signs_in_to_cancel(pool: PgPool) {
    let idp = start_idp().await;
    let t = oidc_app(pool.clone(), &idp).await;
    let cb = login(&t, &idp, "code-1", true).await;
    let s = Session {
        token: cb.cookie("cs_session").unwrap(),
        csrf: cb.cookie("cs_csrf").unwrap(),
        user_id: uuid::Uuid::nil(),
    };
    let del = t
        .json(
            Method::POST,
            "/v1/me/dsar",
            Some(&s),
            json!({ "kind": "delete" }),
        )
        .await;
    assert_eq!(del.status, StatusCode::ACCEPTED, "{:#}", del.body);
    let job = del.body["id"].as_str().unwrap().to_owned();
    t.get("/v1/me", &s)
        .await
        .assert_problem(401, "unauthenticated");

    // Signing in with Google again gives a session, not an error or a new account.
    let again = login(&t, &idp, "code-2", true).await;
    assert_eq!(again.status, StatusCode::FOUND, "{:#}", again.body);
    let s2 = Session {
        token: again
            .cookie("cs_session")
            .expect("restricted session cookie"),
        csrf: again.cookie("cs_csrf").unwrap(),
        user_id: uuid::Uuid::nil(),
    };
    let me = t.get("/v1/me", &s2).await;
    assert_eq!(me.status, StatusCode::OK, "{:#}", me.body);
    assert!(me.body["deletion_scheduled_for"].is_string());
    let (users,): (i64,) = sqlx::query_as("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(users, 1);
    // Nothing else of the app works; cancelling does.
    t.get("/v1/courses", &s2)
        .await
        .assert_problem(401, "unauthenticated");
    let c = t
        .json(
            Method::POST,
            &format!("/v1/me/dsar/{job}/cancel"),
            Some(&s2),
            json!({}),
        )
        .await;
    assert_eq!(c.status, StatusCode::OK, "{:#}", c.body);
    assert_eq!(t.get("/v1/courses", &s2).await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn oidc_rejects_forgery_replay_and_unverified_linking(pool: PgPool) {
    let idp = start_idp().await;
    let t = oidc_app(pool.clone(), &idp).await;

    // Callback not bound to this browser.
    login(&t, &idp, "code-a", false)
        .await
        .assert_problem(400, "bad_request");

    // Replay of a consumed state.
    let ok = login(&t, &idp, "code-b", true).await;
    assert_eq!(ok.status, StatusCode::FOUND);
    let loc_state = {
        let start = t.send(req_get("/v1/auth/oauth/google/start", None)).await;
        query(
            start
                .headers
                .get(header::LOCATION)
                .unwrap()
                .to_str()
                .unwrap(),
        )["state"]
            .clone()
    };
    let cookie = format!("cs_oauth_state={loc_state}");
    t.send(req_get(
        &format!("/v1/auth/oauth/google/callback?code=unknown&state={loc_state}"),
        Some(&cookie),
    ))
    .await
    .assert_problem(401, "invalid_credentials");
    t.send(req_get(
        &format!("/v1/auth/oauth/google/callback?code=unknown&state={loc_state}"),
        Some(&cookie),
    ))
    .await
    .assert_problem(400, "bad_request");

    // Wrong nonce in the ID token.
    idp.lock().unwrap().nonce_override = Some("attacker-nonce".into());
    login(&t, &idp, "code-c", true)
        .await
        .assert_problem(401, "invalid_credentials");
    idp.lock().unwrap().nonce_override = None;

    // An unverified password account with the same email is never auto-linked.
    t.json(
        Method::POST,
        "/v1/auth/register",
        None,
        register_body("mallory@example.com"),
    )
    .await;
    {
        let mut i = idp.lock().unwrap();
        i.sub = "google-sub-mallory".into();
        i.email = "mallory@example.com".into();
    }
    login(&t, &idp, "code-d", true)
        .await
        .assert_problem(409, "email_taken");

    // Provider error and open-redirect attempts.
    t.send(req_get(
        "/v1/auth/oauth/google/callback?error=access_denied",
        None,
    ))
    .await
    .assert_problem(401, "invalid_credentials");
    t.send(req_get(
        "/v1/auth/oauth/google/start?return_to=//evil.example",
        None,
    ))
    .await
    .assert_problem(400, "bad_request");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn unconfigured_providers_are_not_found(pool: PgPool) {
    let t = app(pool, Opts::default());
    t.send(req_get("/v1/auth/oauth/google/start", None))
        .await
        .assert_problem(404, "not_found");
    t.send(req_get(
        "/v1/auth/oauth/apple/callback?code=x&state=y",
        None,
    ))
    .await
    .assert_problem(404, "not_found");
}
