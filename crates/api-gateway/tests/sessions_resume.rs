//! FIX-042: starting a lesson again resumes the open session for it instead of creating
//! (and abandoning) empty ones.

mod common;

use clearspeak_engine::courses::CourseCatalog;
use common::{Opts, app, grant_plus, seed_item};
use sqlx::PgPool;

fn catalog() -> CourseCatalog {
    let mut y = String::from("courses:\n");
    for c in ["a", "b"] {
        y.push_str(&format!(
            "  - id: test-{c}\n    title_key: course.test.title\n    description_key: course.test.description\n    skills: [\"phone:TH\"]\n    lessons:\n"
        ));
        for l in 1..=5 {
            y.push_str(&format!(
                "      - id: test-{c}-{l}\n        title_key: course.test.l{l}.title\n        estimated_minutes: 5\n        skills: [\"phone:TH\"]\n        items:\n"
            ));
            for i in 1..=6 {
                y.push_str(&format!("          - w-{c}{l}-{i}\n"));
            }
        }
    }
    CourseCatalog::parse(&[&y]).expect("test catalog")
}

async fn active_sessions(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM sessions WHERE status = 'active'")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn starting_the_same_lesson_twice_resumes_the_open_session(pool: PgPool) {
    let t = app(
        pool.clone(),
        Opts {
            courses: Some(catalog()),
            ..Opts::default()
        },
    );
    for c in ["a", "b"] {
        for l in 1..=5 {
            for i in 1..=6 {
                seed_item(
                    &pool,
                    &format!("w-{c}{l}-{i}"),
                    "word",
                    "think",
                    &["phone:TH"],
                    &["ja"],
                )
                .await;
            }
        }
    }
    t.state.core.reload_item_bank().await;
    let s = t.register("resume@example.com").await;
    grant_plus(&pool, s.user_id).await;
    let core = &t.state.core;

    let (code, first) = core
        .start_or_resume_lesson(s.user_id, "test-a-1", None)
        .await
        .unwrap();
    assert_eq!(code, 201);
    let (code, again) = core
        .start_or_resume_lesson(s.user_id, "test-a-1", None)
        .await
        .unwrap();
    assert_eq!(code, 200, "resumed, not created");
    assert_eq!(again.session_id, first.session_id);
    assert_eq!(active_sessions(&pool).await, 1);
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(total, 1, "no empty twin was created");

    // A different lesson still replaces the open session.
    let (code, other) = core
        .start_or_resume_lesson(s.user_id, "test-b-1", None)
        .await
        .unwrap();
    assert_eq!(code, 201);
    assert_ne!(other.session_id, first.session_id);
    assert_eq!(active_sessions(&pool).await, 1);

    // Once the session has ended, the lesson starts a new one.
    core.end_session(s.user_id, other.session_id).await.unwrap();
    let (code, fresh) = core
        .start_or_resume_lesson(s.user_id, "test-b-1", None)
        .await
        .unwrap();
    assert_eq!(code, 201);
    assert_ne!(fresh.session_id, other.session_id);
}
