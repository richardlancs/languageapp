//! Closed-loop load test of the Phase 2 engine endpoints (P2-BE-1).
//!
//! ```sh
//! cargo run --release -p clearspeak-api-gateway --example loadtest -- \
//!   --base http://127.0.0.1:8099 --database-url postgres://richardlan@localhost/cs2_backend_load \
//!   --users 50 --duration 60 [--only-next]
//! ```
//!
//! Seeds `--users` learners with session tokens directly in Postgres (the HTTP
//! register endpoint is rate limited per client IP), then runs one virtual user
//! per learner for `--duration` seconds with no think time: start a practice
//! session, then a mix of `GET next` (70%), `POST skip` (5%), `GET session` (5%),
//! `GET progress/summary` (10%) and `GET progress/skills` (10%); when a session is
//! done, `POST end` and start another. `--only-next` sends only `GET next`.
//! Prints throughput and p50/p95/p99 per operation.
#![allow(missing_docs)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clearspeak_core::security::sha256;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use uuid::Uuid;

struct Args {
    base: String,
    database_url: String,
    users: usize,
    duration: Duration,
    only_next: bool,
}

fn args() -> Args {
    let mut a = Args {
        base: "http://127.0.0.1:8099".into(),
        database_url: "postgres://localhost/cs2_backend_load".into(),
        users: 50,
        duration: Duration::from_secs(60),
        only_next: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        match k.as_str() {
            "--base" => a.base = it.next().expect("--base URL"),
            "--database-url" => a.database_url = it.next().expect("--database-url URL"),
            "--users" => a.users = it.next().expect("--users N").parse().expect("N"),
            "--duration" => {
                a.duration =
                    Duration::from_secs(it.next().expect("--duration S").parse().expect("S"))
            }
            "--only-next" => a.only_next = true,
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

async fn seed(db: &str, n: usize) -> Vec<String> {
    let pool = sqlx::PgPool::connect(db).await.expect("db");
    let run = Uuid::new_v4().simple().to_string();
    let mut tokens = Vec::with_capacity(n);
    for i in 0..n {
        let (uid,): (Uuid,) = sqlx::query_as(
            "INSERT INTO users (email, age_confirmed_at) VALUES ($1, now()) RETURNING id",
        )
        .bind(format!("load-{run}-{i}@example.com"))
        .fetch_one(&pool)
        .await
        .expect("user");
        sqlx::query("INSERT INTO user_profiles (user_id, l1) VALUES ($1, 'ja')")
            .bind(uid)
            .execute(&pool)
            .await
            .expect("profile");
        let token = format!("lt{run}{i:04}");
        sqlx::query(
            "INSERT INTO auth_sessions (user_id, token_hash, csrf_hash, expires_at)
             VALUES ($1, $2, $3, now() + interval '1 day')",
        )
        .bind(uid)
        .bind(&sha256(token.as_bytes())[..])
        .bind(&sha256(format!("csrf{token}").as_bytes())[..])
        .execute(&pool)
        .await
        .expect("auth session");
        tokens.push(token);
    }
    tokens
}

type Samples = Arc<Mutex<BTreeMap<&'static str, Vec<Duration>>>>;

struct Vu {
    http: reqwest::Client,
    base: String,
    token: String,
    local: BTreeMap<&'static str, Vec<Duration>>,
    errors: BTreeMap<String, u64>,
}

impl Vu {
    async fn call(
        &mut self,
        op: &'static str,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Option<Value> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let t0 = Instant::now();
        let res = req.send().await;
        let out = match res {
            Ok(r) => {
                let status = r.status();
                let v = r.json::<Value>().await.ok();
                if status.is_success() {
                    v
                } else {
                    *self.errors.entry(format!("{op} {status}")).or_default() += 1;
                    None
                }
            }
            Err(e) => {
                *self.errors.entry(format!("{op} {e}")).or_default() += 1;
                None
            }
        };
        self.local.entry(op).or_default().push(t0.elapsed());
        out
    }

    async fn start(&mut self) -> Option<String> {
        let v = self
            .call(
                "POST /sessions",
                reqwest::Method::POST,
                "/v1/sessions",
                Some(json!({"kind": "practice", "time_budget_s": 3600})),
            )
            .await?;
        v["session_id"].as_str().map(str::to_owned)
    }
}

fn pct(v: &mut [Duration], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_unstable();
    let i = ((v.len() as f64 - 1.0) * p).round() as usize;
    v[i].as_secs_f64() * 1000.0
}

#[tokio::main]
async fn main() {
    let a = args();
    let tokens = seed(&a.database_url, a.users).await;
    let http = reqwest::Client::builder()
        .pool_max_idle_per_host(a.users)
        .build()
        .expect("client");
    let samples: Samples = Arc::default();
    let errors: Arc<Mutex<BTreeMap<String, u64>>> = Arc::default();
    let deadline = Instant::now() + a.duration;
    let started = Instant::now();
    let mut tasks = Vec::new();
    for (i, token) in tokens.into_iter().enumerate() {
        let (http, base, samples, errors, only_next) = (
            http.clone(),
            a.base.clone(),
            samples.clone(),
            errors.clone(),
            a.only_next,
        );
        tasks.push(tokio::spawn(async move {
            let mut vu = Vu {
                http,
                base,
                token,
                local: BTreeMap::new(),
                errors: BTreeMap::new(),
            };
            let mut sid = vu.start().await;
            let mut n: u64 = i as u64;
            while Instant::now() < deadline {
                let Some(s) = sid.clone() else {
                    sid = vu.start().await;
                    continue;
                };
                n = n
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let roll = if only_next { 0 } else { (n >> 33) % 100 };
                match roll {
                    0..70 => {
                        let v = vu
                            .call(
                                "GET next",
                                reqwest::Method::GET,
                                &format!("/v1/sessions/{s}/next"),
                                None,
                            )
                            .await;
                        if v.as_ref().is_some_and(|v| v["done"] == true) {
                            vu.call(
                                "POST end",
                                reqwest::Method::POST,
                                &format!("/v1/sessions/{s}/end"),
                                None,
                            )
                            .await;
                            sid = vu.start().await;
                        }
                    }
                    70..75 => {
                        vu.call(
                            "POST skip",
                            reqwest::Method::POST,
                            &format!("/v1/sessions/{s}/skip"),
                            None,
                        )
                        .await;
                    }
                    75..80 => {
                        vu.call(
                            "GET session",
                            reqwest::Method::GET,
                            &format!("/v1/sessions/{s}"),
                            None,
                        )
                        .await;
                    }
                    80..90 => {
                        vu.call(
                            "GET summary",
                            reqwest::Method::GET,
                            "/v1/progress/summary?tz=Asia/Tokyo",
                            None,
                        )
                        .await;
                    }
                    _ => {
                        vu.call(
                            "GET skills",
                            reqwest::Method::GET,
                            "/v1/progress/skills",
                            None,
                        )
                        .await;
                    }
                }
            }
            let mut all = samples.lock().await;
            for (k, v) in vu.local {
                all.entry(k).or_default().extend(v);
            }
            let mut e = errors.lock().await;
            for (k, v) in vu.errors {
                *e.entry(k).or_default() += v;
            }
        }));
    }
    for t in tasks {
        t.await.expect("vu");
    }
    let wall = started.elapsed().as_secs_f64();
    let mut all = samples.lock().await;
    let mut total: Vec<Duration> = all.values().flatten().copied().collect();
    println!(
        "users={} duration={:.1}s requests={} rps={:.0}",
        a.users,
        wall,
        total.len(),
        total.len() as f64 / wall
    );
    println!(
        "{:<14} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "op", "count", "rps", "p50_ms", "p95_ms", "p99_ms"
    );
    for (k, v) in all.iter_mut() {
        println!(
            "{:<14} {:>8} {:>8.0} {:>8.2} {:>8.2} {:>8.2}",
            k,
            v.len(),
            v.len() as f64 / wall,
            pct(v, 0.50),
            pct(v, 0.95),
            pct(v, 0.99)
        );
    }
    println!(
        "{:<14} {:>8} {:>8.0} {:>8.2} {:>8.2} {:>8.2}",
        "ALL",
        total.len(),
        total.len() as f64 / wall,
        pct(&mut total, 0.50),
        pct(&mut total, 0.95),
        pct(&mut total, 0.99)
    );
    let errors = errors.lock().await;
    let n: u64 = errors.values().sum();
    println!("errors={n} {:?}", *errors);
}
