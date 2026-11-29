//! P5-UX-5: the first API call of each screen runs a fixed number of database
//! statements, however many rows the learner has (no N+1).
//!
//! Every statement sqlx runs emits a `tracing` event on the `sqlx::query` target.
//! A counting layer is installed for the test thread (`#[sqlx::test]` runs on a
//! current-thread runtime, so the guard covers the whole request). Each test
//! measures an endpoint with a small data set, grows the data set, measures again
//! and asserts the two counts are equal. The auth lookup in front of every request
//! is a constant and cancels out.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{Opts, Session, TestApp, app, seed_item};
use serde_json::{Value, json};
use sqlx::PgPool;
use tracing::Subscriber;
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::{Layer, Registry};
use uuid::Uuid;

#[derive(Clone, Default)]
struct Counter(Arc<AtomicUsize>);

impl<S: Subscriber> Layer<S> for Counter {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        // sqlx also logs connection and pool housekeeping on other targets; only
        // statements count. `summary` is the verb (SELECT, INSERT, ...).
        if event.metadata().target() == "sqlx::query" {
            struct HasSummary(bool);
            impl Visit for HasSummary {
                fn record_debug(&mut self, f: &Field, _: &dyn std::fmt::Debug) {
                    if f.name() == "db.statement" || f.name() == "summary" {
                        self.0 = true;
                    }
                }
            }
            let mut v = HasSummary(false);
            event.record(&mut v);
            if v.0 {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
}

/// Run `req` and return `(status, body, statements run)`.
async fn counted(t: &TestApp, counter: &Counter, req: Request<Body>) -> (StatusCode, Value, usize) {
    let before = counter.0.load(Ordering::SeqCst);
    let r = t.send(req).await;
    (r.status, r.body, counter.0.load(Ordering::SeqCst) - before)
}

fn get(path: &str, s: &Session) -> Request<Body> {
    Request::builder()
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .body(Body::empty())
        .unwrap()
}

fn post(path: &str, s: &Session, body: Option<Value>) -> Request<Body> {
    let mut b = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token));
    let body = match body {
        Some(v) => {
            b = b.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    b.body(body).unwrap()
}

fn install() -> (Counter, tracing::subscriber::DefaultGuard) {
    let counter = Counter::default();
    let guard = tracing::subscriber::set_default(Registry::default().with(counter.clone()));
    (counter, guard)
}

const PHONES: [&str; 12] = ["P", "T", "K", "B", "D", "G", "F", "S", "Z", "M", "N", "L"];

async fn seed_mastery(pool: &PgPool, user_id: Uuid, phones: &[&str]) {
    for p in phones {
        let skill = format!("phone:{p}");
        sqlx::query(
            "INSERT INTO mastery_states (user_id, skill_id, state, p_mastery)
             VALUES ($1, $2, jsonb_build_object('user_id', $1::text, 'skill_id', $2::text,
                     'p_mastery', 0.5, 'uncertainty', 0.2, 'stability', 0.0, 'difficulty', 0.0,
                     'attempts', 3), 0.5)",
        )
        .bind(user_id)
        .bind(&skill)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mastery_daily (user_id, skill_id, day, p_mastery, attempts)
             SELECT $1, $2, current_date - g, 0.5, 1 FROM generate_series(0, 9) g",
        )
        .bind(user_id)
        .bind(&skill)
        .execute(pool)
        .await
        .unwrap();
    }
}

/// `n` scored attempts spread over the last days.
async fn seed_attempts(pool: &PgPool, user_id: Uuid, item_id: Uuid, n: i32) {
    sqlx::query(
        "INSERT INTO attempts (user_id, item_id, status, scored_at, created_at)
         SELECT $1, $2, 'scored', now() - (g || ' hours')::interval, now() - (g || ' hours')::interval
         FROM generate_series(1, $3) g",
    )
    .bind(user_id)
    .bind(item_id)
    .bind(n)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn practice_list_statements_do_not_grow_with_items(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("ux5-items@example.com").await;
    for i in 0..3 {
        seed_item(
            &pool,
            &format!("w-a-{i:04}"),
            "word",
            "think",
            &["phone:TH"],
            &["ja"],
        )
        .await;
    }
    let (counter, _g) = install();
    let (st, small, n_small) = counted(&t, &counter, get("/v1/items?limit=50", &s)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(small["items"].as_array().unwrap().len(), 3);
    for i in 0..30 {
        seed_item(
            &pool,
            &format!("w-b-{i:04}"),
            "word",
            "sink",
            &["phone:S"],
            &["ja"],
        )
        .await;
    }
    let (st, big, n_big) = counted(&t, &counter, get("/v1/items?limit=50", &s)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(big["items"].as_array().unwrap().len(), 33);
    assert_eq!(n_small, n_big, "GET /v1/items must not query per item");
    // Guards the counter itself: a broken layer would read 0 and pass every equality.
    assert!(n_big >= 2, "the counter saw no statements");
    assert!(n_big <= 4, "auth lookup + items + audio, got {n_big}");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn today_session_next_is_a_fixed_number_of_statements(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("ux5-next@example.com").await;
    seed_item(&pool, "w-a-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    let started = t
        .send(post(
            "/v1/sessions",
            &s,
            Some(json!({"kind": "practice", "time_budget_s": 300})),
        ))
        .await;
    assert_eq!(started.status, StatusCode::CREATED, "{:#}", started.body);
    let path = format!(
        "/v1/sessions/{}/next",
        started.body["session_id"].as_str().unwrap()
    );
    let (counter, _g) = install();
    // First call picks an item (row lock, bank, state, update); the second re-serves it.
    let (st, _, picked) = counted(&t, &counter, get(&path, &s)).await;
    assert_eq!(st, StatusCode::OK);
    let (st, body, served) = counted(&t, &counter, get(&path, &s)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["done"], false);
    assert!(
        served <= 4,
        "auth + session row + item + audio, got {served}"
    );
    assert!(picked <= 12, "pick path, got {picked}");
    // Growing the bank does not change the cost of serving the pending pick.
    for i in 0..20 {
        seed_item(
            &pool,
            &format!("w-b-{i:04}"),
            "word",
            "sink",
            &["phone:S"],
            &["ja"],
        )
        .await;
    }
    let (_, _, served_big) = counted(&t, &counter, get(&path, &s)).await;
    assert_eq!(served, served_big);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn progress_statements_do_not_grow_with_history(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("ux5-progress@example.com").await;
    let item = seed_item(&pool, "w-a-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    seed_mastery(&pool, s.user_id, &PHONES[..2]).await;
    seed_attempts(&pool, s.user_id, item, 5).await;
    let paths = [
        "/v1/progress/summary?tz=Asia/Tokyo",
        "/v1/progress/skills",
        "/v1/progress/activity?days=30&tz=Asia/Tokyo",
    ];
    let (counter, _g) = install();
    let mut small = Vec::new();
    for p in paths {
        let (st, _, n) = counted(&t, &counter, get(p, &s)).await;
        assert_eq!(st, StatusCode::OK, "{p}");
        small.push(n);
    }
    seed_mastery(&pool, s.user_id, &PHONES[2..]).await;
    seed_attempts(&pool, s.user_id, item, 200).await;
    for (p, n_small) in paths.iter().zip(small) {
        let (st, _, n) = counted(&t, &counter, get(p, &s)).await;
        assert_eq!(st, StatusCode::OK, "{p}");
        assert_eq!(n, n_small, "{p} must not query per skill, day or attempt");
        assert!(n <= 10, "{p}: {n} statements");
    }
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn reports_statements_do_not_grow_with_reports(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("ux5-reports@example.com").await;
    let add = |from: i32, to: i32| {
        let pool = pool.clone();
        let user = s.user_id;
        async move {
            for w in from..=to {
                let week = format!("2025-W{w:02}");
                sqlx::query(
                    "INSERT INTO weekly_reports (user_id, week, report)
                     VALUES ($1, $2, jsonb_build_object('week', $2::text))",
                )
                .bind(user)
                .bind(&week)
                .execute(&pool)
                .await
                .unwrap();
            }
        }
    };
    add(1, 2).await;
    let (counter, _g) = install();
    let (st, small, n_small) = counted(&t, &counter, get("/v1/reports/weekly?limit=50", &s)).await;
    assert_eq!(st, StatusCode::OK, "{small:#}");
    add(3, 40).await;
    let (st, big, n_big) = counted(&t, &counter, get("/v1/reports/weekly?limit=50", &s)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(big["reports"].as_array().unwrap().len(), 40);
    assert_eq!(n_small, n_big, "GET /v1/reports/weekly must be one query");
    assert!(n_big <= 2, "auth + reports, got {n_big}");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn session_summary_is_a_fixed_number_of_statements(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("ux5-summary@example.com").await;
    seed_item(&pool, "w-a-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    let started = t
        .send(post(
            "/v1/sessions",
            &s,
            Some(json!({"kind": "practice", "time_budget_s": 300})),
        ))
        .await;
    let path = format!(
        "/v1/sessions/{}/end",
        started.body["session_id"].as_str().unwrap()
    );
    seed_mastery(&pool, s.user_id, &PHONES).await;
    let (counter, _g) = install();
    let (st, _, first) = counted(&t, &counter, post(&path, &s, None)).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _, replay) = counted(&t, &counter, post(&path, &s, None)).await;
    assert_eq!(st, StatusCode::OK);
    assert!(first <= 12, "end, got {first}");
    assert!(
        replay <= 5,
        "replay returns the stored summary, got {replay}"
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn pricing_plans_need_no_database(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let (counter, _g) = install();
    let req = Request::builder()
        .uri("/v1/plans?region=JP")
        .body(Body::empty())
        .unwrap();
    let (st, _, n) = counted(&t, &counter, req).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(n, 0, "plans are served from the in-memory catalogue");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn courses_and_practice_words_do_not_grow_with_history(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("ux5-courses@example.com").await;
    let item = seed_item(&pool, "w-a-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    seed_item(&pool, "w-a-0002", "word", "thin", &["phone:TH"], &["ja"]).await;
    let scored = |n: i32| {
        let pool = pool.clone();
        let user = s.user_id;
        async move {
            seed_attempts(&pool, user, item, n).await;
            sqlx::query(
                "INSERT INTO attempt_results (attempt_id, result, overall_score, model_version)
                 SELECT a.id, jsonb_build_object('attempt_id', a.id::text, 'overall_0_100', 40, 'model_version', 'm'), 40, 'm'
                 FROM attempts a LEFT JOIN attempt_results r ON r.attempt_id = a.id
                 WHERE a.user_id = $1 AND r.attempt_id IS NULL",
            )
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    let lessons = |ids: Vec<String>| {
        let pool = pool.clone();
        let user = s.user_id;
        async move {
            for id in ids {
                let course = id.rsplit_once('-').unwrap().0.to_owned();
                sqlx::query(
                    "INSERT INTO lesson_progress (user_id, course_id, lesson_id, status, best_score, attempts, completed_at)
                     VALUES ($1, $2, $3, 'completed', 80, 1, now())",
                )
                .bind(user)
                .bind(course)
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
            }
        }
    };
    scored(2).await;
    lessons(vec!["r-and-l-1".into(), "for-you-1".into()]).await;
    let paths = [
        "/v1/courses",
        "/v1/courses/r-and-l",
        "/v1/courses/for-you",
        "/v1/me/practice-words?limit=20",
    ];
    let (counter, _g) = install();
    // Warm the item-bank cache so both measurements read it from memory.
    for p in paths {
        let (st, body, _) = counted(&t, &counter, get(p, &s)).await;
        assert_eq!(st, StatusCode::OK, "{p}: {body:#}");
    }
    let mut small = Vec::new();
    for p in paths {
        let (_, _, n) = counted(&t, &counter, get(p, &s)).await;
        small.push(n);
    }
    scored(150).await;
    let mut more: Vec<String> = (2..=6).map(|i| format!("r-and-l-{i}")).collect();
    more.extend((2..=12).map(|i| format!("for-you-{i}")));
    more.extend((1..=6).map(|i| format!("th-sounds-{i}")));
    lessons(more).await;
    for (p, n_small) in paths.iter().zip(small) {
        let (st, _, n) = counted(&t, &counter, get(p, &s)).await;
        assert_eq!(st, StatusCode::OK, "{p}");
        assert_eq!(n, n_small, "{p} must not query per lesson or attempt");
        assert!((2..=6).contains(&n), "{p}: {n} statements");
    }
}
