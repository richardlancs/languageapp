//! Shared test harness: app wiring with fakes, request helpers, contract validation.
#![allow(dead_code, missing_docs)]

pub mod fake_grpc;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use clearspeak_api_gateway::ws::WsHub;
use clearspeak_api_gateway::{AppState, GatewayConfig, build_router};
use clearspeak_core::fakes::{
    FakeEngine, FakeScorer, FakeScorerMode, MemoryBlobStore, PassthroughAudio, RuleFeedback,
};
use clearspeak_core::oidc::OidcClient;
use clearspeak_core::pipeline::{AnalyticsSink, LearnerConsumer};
use clearspeak_core::ports::{AudioNormaliser, Scorer};
use clearspeak_core::ratelimit::RateLimiter;
use clearspeak_core::{Core, CoreConfig, CoreDeps, Limiters};
use clearspeak_events::bus::InProcessBus;
use clearspeak_llm::{Coach, CoachConfig, CoachProvider, FakeProvider};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

pub const POLICY: &str = "2026-11-01";

/// The OpenAPI document and the WebSocket message schema, for response validation.
pub struct Contract {
    doc: Value,
    ws: Value,
}

pub fn contract() -> &'static Contract {
    static C: OnceLock<Contract> = OnceLock::new();
    C.get_or_init(|| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../openapi");
        let yaml = std::fs::read_to_string(format!("{dir}/openapi.yaml")).expect("openapi.yaml");
        let doc: Value = serde_yaml::from_str(&yaml).expect("parse openapi.yaml");
        let ws: Value = serde_json::from_str(
            &std::fs::read_to_string(format!("{dir}/ws-messages.schema.json")).expect("ws schema"),
        )
        .expect("parse ws schema");
        Contract { doc, ws }
    })
}

impl Contract {
    /// Assert `instance` validates against `#/components/schemas/{name}`.
    pub fn assert_schema(&self, name: &str, instance: &Value) {
        let mut root = self.doc.clone();
        root["$ref"] = json!(format!("#/components/schemas/{name}"));
        let v = jsonschema::options()
            .with_draft(jsonschema::Draft::Draft202012)
            .should_validate_formats(true)
            .build(&root)
            .expect("build validator");
        let errs: Vec<String> = v
            .iter_errors(instance)
            .map(|e| format!("{e} at {}", e.instance_path))
            .collect();
        assert!(
            errs.is_empty(),
            "{name} schema violations: {errs:#?}\ninstance: {instance:#}"
        );
    }

    /// Assert a server WebSocket frame validates against `ServerMessage`.
    pub fn assert_ws(&self, msg: &Value) {
        let mut root = self.ws.clone();
        root["oneOf"] = json!([{ "$ref": "#/$defs/ServerMessage" }]);
        let v = jsonschema::options()
            .with_draft(jsonschema::Draft::Draft202012)
            .should_validate_formats(true)
            .with_resource(
                "https://clearspeak.app/schemas/openapi.yaml",
                jsonschema::Draft::Draft202012.create_resource(self.doc.clone()),
            )
            .build(&root)
            .expect("build ws validator");
        let errs: Vec<String> = v
            .iter_errors(msg)
            .map(|e| format!("{e} at {}", e.instance_path))
            .collect();
        assert!(
            errs.is_empty(),
            "ws message violations: {errs:#?}\nmessage: {msg:#}"
        );
    }
}

pub struct Opts {
    pub scorer: Arc<dyn Scorer>,
    pub audio: Arc<dyn AudioNormaliser>,
    pub scoring_timeout: Duration,
    pub limiters: Limiters,
    pub phase3: clearspeak_core::Phase3Deps,
    pub oidc: HashMap<String, OidcClient>,
    pub phase4: clearspeak_core::Phase4Deps,
    /// Coach provider (`None` = coach off).
    pub coach: Option<Arc<dyn CoachProvider>>,
    /// Register the pipeline consumers on the in-process bus.
    pub consumers: bool,
    /// Publish to this instead of the in-process bus (handlers still go on the bus).
    pub publisher: Option<Arc<dyn clearspeak_events::EventPublisher>>,
    /// Authored courses (`None` = the built-in catalog).
    pub courses: Option<clearspeak_engine::courses::CourseCatalog>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            scorer: Arc::new(FakeScorer::new(FakeScorerMode::Ok, Duration::ZERO)),
            audio: Arc::new(PassthroughAudio),
            scoring_timeout: Duration::from_millis(1500),
            limiters: relaxed_limiters(),
            phase3: Default::default(),
            oidc: HashMap::new(),
            phase4: Default::default(),
            coach: Some(Arc::new(FakeProvider::default())),
            consumers: true,
            publisher: None,
            courses: None,
        }
    }
}

pub fn relaxed_limiters() -> Limiters {
    let big = || RateLimiter::new(1_000_000, Duration::from_secs(60));
    Limiters {
        login_account: big(),
        login_client: big(),
        register_client: big(),
        attempts_user: big(),
    }
}

pub struct TestApp {
    pub router: Router,
    pub state: AppState,
    pub blobs: Arc<MemoryBlobStore>,
    pub events: InProcessBus,
    pub pool: PgPool,
}

pub fn app(pool: PgPool, opts: Opts) -> TestApp {
    let hub = Arc::new(WsHub::default());
    let blobs = Arc::new(MemoryBlobStore::new("http://127.0.0.1:8080"));
    let events = InProcessBus::default();
    let core = Core::new(CoreDeps {
        pool: pool.clone(),
        blobs: blobs.clone(),
        reference_blobs: blobs.clone(),
        audio: opts.audio,
        scorer: opts.scorer,
        feedback: Arc::new(RuleFeedback),
        notifier: hub.clone(),
        events: opts
            .publisher
            .clone()
            .unwrap_or_else(|| Arc::new(events.clone())),
        engine: Arc::new(FakeEngine::default()),
        coach: opts
            .coach
            .map(|p| Arc::new(Coach::new(Some(p), CoachConfig::default()))),
        oidc: opts.oidc,
        config: CoreConfig {
            scoring_timeout: opts.scoring_timeout,
            courses: opts
                .courses
                .map(Arc::new)
                .unwrap_or_else(|| CoreConfig::default().courses),
            ..CoreConfig::default()
        },
        limiters: opts.limiters,
        phase3: opts.phase3,
        phase4: opts.phase4,
    });
    if opts.consumers {
        events.register(LearnerConsumer::new(&core));
        events.register(AnalyticsSink::new(&core));
    }
    let cfg = GatewayConfig::for_tests("postgres://unused");
    let state = AppState {
        core,
        hub,
        cfg: Arc::new(cfg),
        dev_blobs: Some(blobs.clone()),
    };
    TestApp {
        router: build_router(state.clone()),
        state,
        blobs,
        events,
        pool,
    }
}

pub struct Resp {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Resp {
    pub fn set_cookies(&self) -> Vec<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_owned))
            .collect()
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        self.set_cookies().into_iter().find_map(|c| {
            let first = c.split(';').next()?.to_owned();
            let (k, v) = first.split_once('=')?;
            (k == name).then(|| v.to_owned())
        })
    }

    /// Assert a problem+json body with this status and code (validated against `Problem`).
    pub fn assert_problem(&self, status: u16, code: &str) {
        assert_eq!(self.status.as_u16(), status, "body: {:#}", self.body);
        assert_eq!(
            self.headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/problem+json")
        );
        assert_eq!(self.body["code"], code, "body: {:#}", self.body);
        assert!(
            self.body["instance"]
                .as_str()
                .is_some_and(|s| s.starts_with("req_"))
        );
        contract().assert_schema("Problem", &self.body);
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub token: String,
    pub csrf: String,
    pub user_id: Uuid,
}

impl TestApp {
    /// Publish the outbox and wait for every consumer (including cascades).
    pub async fn settle(&self) {
        for _ in 0..100 {
            let _ = self.state.core.flush_outbox().await;
            self.events.drain().await;
            if self.state.core.outbox_pending().await.unwrap() == 0 {
                let _ = self.state.core.flush_outbox().await;
                self.events.drain().await;
                if self.state.core.outbox_pending().await.unwrap() == 0 {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("outbox did not settle");
    }

    pub async fn send(&self, req: Request<Body>) -> Resp {
        let res = self.router.clone().oneshot(req).await.expect("router");
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        Resp {
            status,
            headers,
            body,
        }
    }

    pub async fn json(&self, method: Method, path: &str, s: Option<&Session>, body: Value) -> Resp {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(s) = s {
            b = b.header(header::AUTHORIZATION, format!("Bearer {}", s.token));
        }
        self.send(b.body(Body::from(body.to_string())).unwrap())
            .await
    }

    pub async fn get(&self, path: &str, s: &Session) -> Resp {
        let req = Request::builder()
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .body(Body::empty())
            .unwrap();
        self.send(req).await
    }

    pub async fn register(&self, email: &str) -> Session {
        let r = self
            .json(
                Method::POST,
                "/v1/auth/register",
                None,
                register_body(email),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
        Session {
            token: r.body["token"].as_str().unwrap().to_owned(),
            csrf: r.cookie("cs_csrf").unwrap(),
            user_id: Uuid::parse_str(r.body["user"]["id"].as_str().unwrap()).unwrap(),
        }
    }

    pub async fn multipart_attempt(
        &self,
        s: &Session,
        item_id: Uuid,
        audio: &[u8],
        ct: &str,
        key: Option<&str>,
    ) -> Resp {
        let boundary = "XcsBoundary7";
        let mut body = Vec::new();
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"item_id\"\r\n\r\n{item_id}\r\n").as_bytes(),
        );
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a\"\r\nContent-Type: {ct}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(audio);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut b = Request::builder()
            .method(Method::POST)
            .uri("/v1/attempts")
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            );
        if let Some(k) = key {
            b = b.header("idempotency-key", k);
        }
        self.send(b.body(Body::from(body)).unwrap()).await
    }

    /// Wait for the attempt to reach `scored` or `failed` via the hub; returns every frame seen.
    pub async fn wait_done(
        rx: &mut tokio::sync::broadcast::Receiver<Arc<str>>,
        attempt_id: &str,
    ) -> Vec<Value> {
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let msg = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .expect("timed out waiting")
                .expect("hub");
            let v: Value = serde_json::from_str(&msg).unwrap();
            if v["payload"]["attempt_id"] != attempt_id {
                continue;
            }
            let done = v["type"] == "attempt.result" || v["payload"]["status"] == "failed";
            seen.push(v);
            if done {
                return seen;
            }
        }
    }
}

pub fn register_body(email: &str) -> Value {
    json!({
        "email": email,
        "password": "correct-horse-battery-staple",
        "display_name": "Ann",
        "l1": "ja",
        "target_accent": "us",
        "country_code": "JP",
        "age_confirmed": true,
        "consents": [
            { "type": "terms_of_service", "policy_version": POLICY, "granted": true },
            { "type": "privacy_policy", "policy_version": POLICY, "granted": true },
            { "type": "audio_processing", "policy_version": POLICY, "granted": true },
            { "type": "model_training", "policy_version": POLICY, "granted": false }
        ]
    })
}

/// Insert one item (+ reference audio) and return its ID.
pub async fn seed_item(
    pool: &PgPool,
    content_id: &str,
    kind: &str,
    text: &str,
    skills: &[&str],
    l1: &[&str],
) -> Uuid {
    let skills: Vec<String> = skills.iter().map(|s| (*s).to_owned()).collect();
    let l1: Vec<String> = l1.iter().map(|s| (*s).to_owned()).collect();
    let (id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO items (content_id, kind, text, phones, skills, primary_skill, level, l1_tags, phones_uk, meta)
         VALUES ($1, $2, $3, 'TH IH1 NG K / S IH1 NG K', $4::text[]::skill_id[], $5, 'A2', $6::text[]::l1_code[],
                 'TH IH1 NG K / S IH1 NG K',
                 '{\"target_phonemes\": [\"TH\", \"S\"], \"uk_needs_review\": true,
                   \"contrast\": {\"a\": \"TH\", \"b\": \"S\", \"position\": \"onset\"},
                   \"words\": [{\"word\": \"think\", \"us\": \"TH IH1 NG K\", \"uk\": \"TH IH1 NG K\"}]}')
         RETURNING id",
    )
    .bind(content_id)
    .bind(kind)
    .bind(text)
    .bind(&skills)
    .bind(skills.first())
    .bind(&l1)
    .fetch_one(pool)
    .await
    .expect("seed item");
    sqlx::query(
        "INSERT INTO item_audio (item_id, accent, voice, storage_key, mime_type, duration_ms, sample_rate_hz, source)
         VALUES ($1, 'us', 'us-a', $2, 'audio/wav', 1450, 24000, 'tts')",
    )
    .bind(id)
    .bind(format!("ref/{content_id}/us-a.wav"))
    .execute(pool)
    .await
    .expect("seed audio");
    id
}

/// Give a learner an active Plus subscription (unlimited read attempts), for tests that
/// make more attempts than the free plan's daily limit.
pub async fn grant_plus(pool: &PgPool, user_id: Uuid) {
    sqlx::query(
        "INSERT INTO subscriptions (user_id, plan_id, status, interval, current_period_end, last_event_at)
         VALUES ($1, 'plus', 'active', 'month', now() + interval '30 days', now())",
    )
    .bind(user_id)
    .execute(pool)
    .await
    .expect("grant plus");
}
