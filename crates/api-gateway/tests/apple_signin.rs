//! Sign in with Apple (Phase 4, interface 4) against a local fake Apple: the ES256
//! client-secret JWT, the `form_post` web callback and the native identity-token route.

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
use clearspeak_core::oidc::{AppleSecret, OidcClient, OidcConfig};
use clearspeak_core::security::{b64url, sha256};
use common::{Opts, Session, TestApp, app, contract};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde_json::{Value, json};
use sqlx::PgPool;

const SERVICES_ID: &str = "com.example.clearspeak.web";
const BUNDLE_ID: &str = "com.example.clearspeak";
const TEAM_ID: &str = "TEAM123456";
const KEY_ID: &str = "KEY1234567";

struct Apple {
    base: String,
    /// Apple's own signing key (ID tokens).
    id_pkcs8: Vec<u8>,
    jwk: Value,
    /// The team's key whose public half verifies client secrets (x, y).
    team_pub: (String, String),
    /// code -> (code_challenge, nonce)
    codes: HashMap<String, (String, String)>,
    secrets_seen: u32,
}

type Shared = Arc<Mutex<Apple>>;

async fn discovery(State(s): State<Shared>) -> Json<Value> {
    let base = s.lock().unwrap().base.clone();
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/auth/authorize"),
        "token_endpoint": format!("{base}/auth/token"),
        "jwks_uri": format!("{base}/auth/keys"),
    }))
}

async fn keys(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "keys": [s.lock().unwrap().jwk.clone()] }))
}

fn mint(a: &Apple, aud: &str, sub: &str, nonce: &str) -> String {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let claims = json!({
        "iss": a.base, "aud": aud, "sub": sub, "email": "relay@privaterelay.example",
        "email_verified": "true", "nonce": nonce, "iat": now, "exp": now + 300,
    });
    let mut h = Header::new(Algorithm::ES256);
    h.kid = Some("k1".into());
    jsonwebtoken::encode(&h, &claims, &EncodingKey::from_ec_der(&a.id_pkcs8)).unwrap()
}

async fn token(
    State(s): State<Shared>,
    Form(f): Form<HashMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    let mut a = s.lock().unwrap();
    if f.get("client_id").map(String::as_str) != Some(SERVICES_ID) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    // The client secret must be an ES256 JWT signed by the team's key.
    let secret = f.get("client_secret").ok_or(StatusCode::UNAUTHORIZED)?;
    let header = jsonwebtoken::decode_header(secret).map_err(|_| StatusCode::UNAUTHORIZED)?;
    if header.alg != Algorithm::ES256 || header.kid.as_deref() != Some(KEY_ID) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let key = DecodingKey::from_ec_components(&a.team_pub.0, &a.team_pub.1).unwrap();
    let mut v = Validation::new(Algorithm::ES256);
    v.set_issuer(&[TEAM_ID]);
    v.set_audience(&[a.base.as_str()]);
    v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    let data =
        jsonwebtoken::decode::<Value>(secret, &key, &v).map_err(|_| StatusCode::UNAUTHORIZED)?;
    if data.claims["sub"] != SERVICES_ID {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let exp = data.claims["exp"].as_i64().unwrap();
    let iat = data.claims["iat"].as_i64().unwrap();
    if exp - iat > 600 {
        return Err(StatusCode::UNAUTHORIZED);
    }
    a.secrets_seen += 1;
    let (challenge, nonce) = a
        .codes
        .remove(f.get("code").ok_or(StatusCode::BAD_REQUEST)?)
        .ok_or(StatusCode::BAD_REQUEST)?;
    let verifier = f.get("code_verifier").ok_or(StatusCode::BAD_REQUEST)?;
    if b64url(&sha256(verifier.as_bytes())) != challenge {
        return Err(StatusCode::BAD_REQUEST);
    }
    let id_token = mint(&a, SERVICES_ID, "apple-sub-001", &nonce);
    Ok(Json(
        json!({ "access_token": "at", "token_type": "Bearer", "expires_in": 300, "id_token": id_token }),
    ))
}

fn std_b64(data: &[u8]) -> String {
    let mut s = b64url(data).replace('-', "+").replace('_', "/");
    while !s.len().is_multiple_of(4) {
        s.push('=');
    }
    s
}

async fn start_apple() -> (Shared, String) {
    let rng = SystemRandom::new();
    let id_doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    let id_kp =
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, id_doc.as_ref()).unwrap();
    let p = id_kp.public_key().as_ref();
    let jwk = json!({ "kty": "EC", "crv": "P-256", "kid": "k1", "alg": "ES256", "use": "sig",
        "x": b64url(&p[1..33]), "y": b64url(&p[33..65]) });
    // The team's `.p8`: PKCS#8 PEM.
    let team_doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    let team_kp =
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, team_doc.as_ref()).unwrap();
    let t = team_kp.public_key().as_ref();
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        std_b64(team_doc.as_ref())
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let shared = Arc::new(Mutex::new(Apple {
        base,
        id_pkcs8: id_doc.as_ref().to_vec(),
        jwk,
        team_pub: (b64url(&t[1..33]), b64url(&t[33..65])),
        codes: HashMap::new(),
        secrets_seen: 0,
    }));
    let router = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/auth/keys", get(keys))
        .route("/auth/token", post(token))
        .with_state(shared.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (shared, pem)
}

async fn apple_app(pool: PgPool, apple: &Shared, pem: &str) -> TestApp {
    let client = OidcClient::new(OidcConfig {
        provider: "apple".into(),
        issuer: apple.lock().unwrap().base.clone(),
        client_id: SERVICES_ID.into(),
        client_secret: None,
        redirect_url: "https://api.example.test/v1/auth/oauth/apple/callback".into(),
        scopes: "openid email name".into(),
        apple: Some(AppleSecret {
            team_id: TEAM_ID.into(),
            key_id: KEY_ID.into(),
            private_key: pem.into(),
        }),
        form_post: true,
        native_audiences: vec![BUNDLE_ID.into()],
    })
    .unwrap();
    app(
        pool,
        Opts {
            oidc: HashMap::from([("apple".to_owned(), client)]),
            ..Opts::default()
        },
    )
}

fn native(token: &str, nonce: &str) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/v1/auth/apple/native")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "identity_token": token, "nonce": nonce }).to_string(),
        ))
        .unwrap()
}

fn sha_hex(s: &str) -> String {
    sha256(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn web_flow_uses_form_post_a_signed_client_secret_and_a_cross_site_cookie(pool: PgPool) {
    let (apple, pem) = start_apple().await;
    let t = apple_app(pool, &apple, &pem).await;

    let cfg = t
        .send(
            Request::builder()
                .uri("/v1/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(cfg.body["oauth"]["apple"], true);

    let start = t
        .send(
            Request::builder()
                .uri("/v1/auth/oauth/apple/start?return_to=/review")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(start.status, StatusCode::FOUND, "{:#}", start.body);
    let loc = start
        .headers
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let q: HashMap<String, String> = url::Url::parse(&loc)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    assert_eq!(q["response_mode"], "form_post");
    assert_eq!(q["scope"], "openid email name");
    assert_eq!(q["client_id"], SERVICES_ID);
    // Apple POSTs the callback cross-site: only SameSite=None; Secure cookies are sent.
    let set = start
        .set_cookies()
        .into_iter()
        .find(|c| c.starts_with("cs_oauth_state="))
        .unwrap();
    assert!(
        set.contains("SameSite=None") && set.contains("Secure"),
        "{set}"
    );

    let state = q["state"].clone();
    apple.lock().unwrap().codes.insert(
        "apple-code-1".into(),
        (q["code_challenge"].clone(), q["nonce"].clone()),
    );
    let form = format!("code=apple-code-1&state={state}&user=%7B%22name%22%3A%7B%7D%7D");
    let post_cb = |cookie: Option<String>, form: String| {
        let mut b = Request::builder()
            .method(Method::POST)
            .uri("/v1/auth/oauth/apple/callback")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, c);
        }
        b.body(Body::from(form)).unwrap()
    };
    // Without the cookie the sign-in is not bound to this browser.
    t.send(post_cb(None, form.clone()))
        .await
        .assert_problem(400, "bad_request");
    // (The failed attempt consumed the state; start again.)
    let start = t
        .send(
            Request::builder()
                .uri("/v1/auth/oauth/apple/start?return_to=/review")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    let loc = start
        .headers
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let q: HashMap<String, String> = url::Url::parse(&loc)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let state = q["state"].clone();
    apple.lock().unwrap().codes.insert(
        "apple-code-2".into(),
        (q["code_challenge"].clone(), q["nonce"].clone()),
    );
    let cb = t
        .send(post_cb(
            Some(format!("cs_oauth_state={state}")),
            format!("code=apple-code-2&state={state}"),
        ))
        .await;
    assert_eq!(cb.status, StatusCode::SEE_OTHER, "{:#}", cb.body);
    assert_eq!(
        cb.headers.get(header::LOCATION).unwrap(),
        "http://localhost:5173/review"
    );
    assert_eq!(apple.lock().unwrap().secrets_seen, 1);
    let s = Session {
        token: cb.cookie("cs_session").expect("session"),
        csrf: String::new(),
        user_id: uuid::Uuid::nil(),
    };
    let me = t.get("/v1/me", &s).await;
    assert_eq!(me.body["email"], "relay@privaterelay.example");
    // The state cookie is cleared with the same attributes.
    let cleared = cb
        .set_cookies()
        .into_iter()
        .find(|c| c.starts_with("cs_oauth_state=;"))
        .unwrap();
    assert!(
        cleared.contains("Max-Age=0") && cleared.contains("SameSite=None"),
        "{cleared}"
    );

    // Provider error on the POST callback.
    t.send(post_cb(None, "error=user_cancelled_authorize".into()))
        .await
        .assert_problem(401, "invalid_credentials");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn native_sign_in_verifies_signature_audience_and_nonce(pool: PgPool) {
    let (apple, pem) = start_apple().await;
    let t = apple_app(pool.clone(), &apple, &pem).await;
    let raw = "raw-nonce-0123456789";

    // iOS passes the hashed nonce to the sheet, so the token carries the hash.
    let tok = mint(
        &apple.lock().unwrap(),
        BUNDLE_ID,
        "apple-native-sub",
        &sha_hex(raw),
    );
    let r = t.send(native(&tok, raw)).await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    contract().assert_schema("AuthSession", &r.body);
    assert!(r.cookie("cs_session").is_some());
    let user = r.body["user"]["id"].clone();

    // Same Apple subject: same account (also with the raw nonce in the token and the web
    // Services ID as audience).
    let tok2 = mint(&apple.lock().unwrap(), SERVICES_ID, "apple-native-sub", raw);
    let r2 = t.send(native(&tok2, raw)).await;
    assert_eq!(r2.status, StatusCode::OK, "{:#}", r2.body);
    assert_eq!(r2.body["user"]["id"], user);
    let (n,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM oauth_identities WHERE provider = 'apple'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(n, 1);

    // Rejections: wrong nonce, wrong audience, forged signature, junk, bad shape.
    let wrong_nonce = t.send(native(&tok, "another-nonce-123456")).await;
    wrong_nonce.assert_problem(401, "invalid_credentials");
    let wrong_aud = mint(
        &apple.lock().unwrap(),
        "com.attacker.app",
        "apple-native-sub",
        &sha_hex(raw),
    );
    t.send(native(&wrong_aud, raw))
        .await
        .assert_problem(401, "invalid_credentials");
    let mut forged = tok.clone();
    forged.replace_range(forged.len() - 6.., "AAAAAA");
    t.send(native(&forged, raw))
        .await
        .assert_problem(401, "invalid_credentials");
    t.send(native("not-a-jwt", raw))
        .await
        .assert_problem(401, "invalid_credentials");
    t.send(native(&tok, "short"))
        .await
        .assert_problem(422, "validation_failed");
    t.send(native("", raw))
        .await
        .assert_problem(422, "validation_failed");
    t.send(
        Request::builder()
            .method(Method::POST)
            .uri("/v1/auth/apple/native")
            .header(header::CONTENT_TYPE, "text/plain")
            .body(Body::from("x"))
            .unwrap(),
    )
    .await
    .assert_problem(415, "unsupported_media_type");
}
