//! API 1.4: courses, lessons, practice words, and SessionSummary.lesson / .streak.
//! Uses `FakeEngine` and a small test catalog over seeded items.

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use clearspeak_core::fakes::sample_result;
use clearspeak_core::ports::{ScoreInput, Scorer, ScoringFailure};
use clearspeak_domain::ScoringResult;
use clearspeak_engine::courses::CourseCatalog;
use common::{Opts, Session, TestApp, app, contract, grant_plus, seed_item};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const AUDIO: &[u8] = b"RIFF-fake-audio-bytes-for-the-passthrough-normaliser-0123456789";
const LESSONS: usize = 5;
const PER_LESSON: usize = 6;

fn course_yaml(id: &str, skill: &str, item: &str) -> String {
    let mut y = format!(
        "  - id: {id}\n    title_key: course.test.title\n    description_key: course.test.description\n    skills: [\"{skill}\"]\n    lessons:\n"
    );
    for l in 1..=LESSONS {
        y.push_str(&format!(
            "      - id: {id}-{l}\n        title_key: course.test.l{l}.title\n        estimated_minutes: 5\n        skills: [\"{skill}\"]\n        items:\n"
        ));
        for i in 1..=PER_LESSON {
            y.push_str(&format!("          - w-{item}{l}-{i}\n"));
        }
    }
    y
}

/// `test-th` over the seeded items; with `second`, also `test-ih` (items not seeded).
fn catalog_with(second: bool) -> CourseCatalog {
    let mut y = String::from("courses:\n");
    y.push_str(&course_yaml("test-th", "phone:TH", "t"));
    if second {
        y.push_str(&course_yaml("test-ih", "phone:IH", "i"));
    }
    CourseCatalog::parse(&[&y]).expect("test catalog")
}

fn catalog() -> CourseCatalog {
    catalog_with(false)
}

/// Lesson items plus four practice-word candidates (two TH, two IH).
async fn seed_bank(pool: &PgPool) -> Vec<Uuid> {
    let mut extra = Vec::new();
    for l in 1..=LESSONS {
        for i in 1..=PER_LESSON {
            seed_item(
                pool,
                &format!("w-t{l}-{i}"),
                "word",
                "think",
                &["phone:TH"],
                &["ja"],
            )
            .await;
        }
    }
    for (cid, skill) in [
        ("w-x-th-1", "phone:TH"),
        ("w-x-th-2", "phone:TH"),
        ("w-x-ih-1", "phone:IH"),
        ("w-x-ih-2", "phone:IH"),
    ] {
        extra.push(seed_item(pool, cid, "word", "sit", &[skill], &["ja"]).await);
    }
    extra
}

async fn setup(pool: &PgPool) -> (TestApp, Session, Vec<Uuid>) {
    setup_with(pool, catalog()).await
}

async fn setup_with(pool: &PgPool, cat: CourseCatalog) -> (TestApp, Session, Vec<Uuid>) {
    let t = app(
        pool.clone(),
        Opts {
            courses: Some(cat),
            ..Opts::default()
        },
    );
    let extra = seed_bank(pool).await;
    t.state.core.reload_item_bank().await;
    let s = t.register("courses@example.com").await;
    grant_plus(pool, s.user_id).await;
    (t, s, extra)
}

fn post(path: &str, s: &Session, key: Option<&str>) -> Request<Body> {
    let mut b = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token));
    if let Some(k) = key {
        b = b.header("idempotency-key", k);
    }
    b.body(Body::empty()).unwrap()
}

/// Multipart attempt for an item in a session; waits until it is scored.
async fn record(t: &TestApp, s: &Session, item: &str, session: &str) {
    let mut rx = t.state.hub.subscribe(s.user_id);
    let boundary = "XcsBoundary5";
    let mut body = Vec::new();
    for (k, v) in [("item_id", item), ("session_id", session)] {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(AUDIO);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/attempts")
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let r = t.send(req).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:#}", r.body);
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
}

/// Play a lesson session to the end: record every item (or skip all but the first when
/// `skip_rest`). Returns the served item IDs.
async fn play(t: &TestApp, s: &Session, sid: &str, skip_rest: bool) -> Vec<String> {
    play_choices(t, s, sid, skip_rest)
        .await
        .iter()
        .map(|c| c["item_id"].as_str().unwrap().to_owned())
        .collect()
}

/// Like [`play`], returning the served `ItemChoice`s.
async fn play_choices(t: &TestApp, s: &Session, sid: &str, skip_rest: bool) -> Vec<Value> {
    let mut served: Vec<Value> = Vec::new();
    for _ in 0..30 {
        let n = t.get(&format!("/v1/sessions/{sid}/next"), s).await;
        assert_eq!(n.status, StatusCode::OK, "{:#}", n.body);
        contract().assert_schema("SessionNext", &n.body);
        if n.body["done"] == true {
            return served;
        }
        let item = n.body["choice"]["item_id"].as_str().unwrap().to_owned();
        served.push(n.body["choice"].clone());
        if skip_rest && served.len() > 1 {
            let r = t
                .send(post(&format!("/v1/sessions/{sid}/skip"), s, None))
                .await;
            assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
        } else {
            record(t, s, &item, sid).await;
        }
    }
    panic!("lesson did not finish");
}

fn lesson<'a>(course: &'a Value, id: &str) -> &'a Value {
    course["lessons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == id)
        .unwrap()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn courses_list_start_finish_unlocks_next_and_fills_summary(pool: PgPool) {
    let (t, s, extra) = setup(&pool).await;

    // Listing: the test course and For you; a new learner gets the authored course recommended.
    let list = t.get("/v1/courses", &s).await;
    assert_eq!(list.status, StatusCode::OK, "{:#}", list.body);
    contract().assert_schema("CourseList", &list.body);
    let courses = list.body["courses"].as_array().unwrap();
    assert_eq!(courses.len(), 2);
    assert_eq!(courses[0]["id"], "test-th");
    assert_eq!(courses[0]["kind"], "authored");
    assert_eq!(courses[0]["lesson_count"], LESSONS);
    assert_eq!(courses[0]["next_lesson_id"], "test-th-1");
    assert_eq!(courses[0]["recommended"], true);
    assert_eq!(courses[1]["id"], "for-you");
    assert_eq!(courses[1]["kind"], "generated");
    assert_eq!(courses[1]["recommended"], false);
    assert_eq!(courses[0]["status"], "not_started");
    assert_eq!(courses[0]["last_activity_at"], Value::Null);
    assert_eq!(courses[1]["status"], "not_started");

    let detail = t.get("/v1/courses/test-th", &s).await;
    assert_eq!(detail.status, StatusCode::OK, "{:#}", detail.body);
    contract().assert_schema("CourseDetail", &detail.body);
    assert_eq!(lesson(&detail.body, "test-th-1")["status"], "available");
    assert_eq!(lesson(&detail.body, "test-th-2")["status"], "locked");
    assert_eq!(
        lesson(&detail.body, "test-th-1")["item_count"],
        PER_LESSON + 2
    );
    t.get("/v1/courses/nope", &s)
        .await
        .assert_problem(404, "not_found");
    t.get("/v1/courses/Bad_Id", &s)
        .await
        .assert_problem(400, "bad_request");

    // Locked and unknown lessons.
    t.send(post("/v1/lessons/test-th-2/start", &s, None))
        .await
        .assert_problem(409, "invalid_state");
    t.send(post("/v1/lessons/test-th-9/start", &s, None))
        .await
        .assert_problem(404, "not_found");

    // Start lesson 1 (idempotent).
    let r = t
        .send(post(
            "/v1/lessons/test-th-1/start",
            &s,
            Some("lesson-key-0001"),
        ))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    contract().assert_schema("Session", &r.body);
    assert_eq!(
        r.body["lesson"],
        json!({"lesson_id": "test-th-1", "course_id": "test-th", "index": 1,
               "lesson_count": LESSONS, "item_count": PER_LESSON + 2})
    );
    assert_eq!(r.body["target_items"], PER_LESSON + 2);
    let sid = r.body["session_id"].as_str().unwrap().to_owned();
    let again = t
        .send(post(
            "/v1/lessons/test-th-1/start",
            &s,
            Some("lesson-key-0001"),
        ))
        .await;
    assert_eq!(again.body["session_id"], sid.as_str());
    let in_progress = t.get("/v1/courses/test-th", &s).await;
    assert_eq!(
        lesson(&in_progress.body, "test-th-1")["status"],
        "in_progress"
    );
    assert_eq!(in_progress.body["status"], "in_progress");
    assert!(in_progress.body["last_activity_at"].is_string());

    // Play it: listed items in order with 2 practice words interleaved, no repeats.
    let choices = play_choices(&t, &s, &sid, false).await;
    for c in &choices {
        // Every pick is on the lesson's sound and says so (FakeEngine names it "The TH sound").
        assert_eq!(c["skill_id"], "phone:TH", "{c:#}");
        assert!(c["why"].as_str().unwrap().contains("The TH sound"), "{c:#}");
    }
    let served: Vec<String> = choices
        .iter()
        .map(|c| c["item_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(served.len(), PER_LESSON + 2);
    let mut uniq = served.clone();
    uniq.sort();
    uniq.dedup();
    assert_eq!(uniq.len(), served.len());
    let mut listed = Vec::new();
    for i in 1..=PER_LESSON {
        listed.push(item_id(&pool, &format!("w-t1-{i}")).await.to_string());
    }
    let reviews: Vec<&String> = served.iter().filter(|i| !listed.contains(i)).collect();
    assert_eq!(reviews.len(), 2, "two practice words");
    // Practice words exercise the course's sound: never the IH extras.
    let ih: Vec<String> = extra[2..].iter().map(Uuid::to_string).collect();
    assert!(
        reviews.iter().all(|r| !ih.contains(r)),
        "off-topic practice word"
    );
    let in_order: Vec<&String> = served.iter().filter(|i| listed.contains(i)).collect();
    assert_eq!(
        in_order,
        listed.iter().collect::<Vec<_>>(),
        "listed items in order"
    );
    assert_eq!(served[0], listed[0], "a lesson starts on a lesson item");

    let end = t
        .send(post(&format!("/v1/sessions/{sid}/end"), &s, None))
        .await;
    assert_eq!(end.status, StatusCode::OK, "{:#}", end.body);
    contract().assert_schema("SessionSummary", &end.body);
    let l = &end.body["lesson"];
    assert_eq!(l["lesson_id"], "test-th-1");
    assert_eq!(l["completed"], true);
    assert_eq!(l["score_0_100"], 62);
    assert_eq!(l["course_progress_before_0_1"], 0.0);
    assert_eq!(l["course_progress_after_0_1"], 0.2);
    assert_eq!(l["next_lesson_id"], "test-th-2");
    assert_eq!(l["next_course_id"], Value::Null);
    assert_eq!(
        end.body["streak"],
        json!({"before_days": 0, "after_days": 1, "increased": true})
    );
    let end2 = t
        .send(post(&format!("/v1/sessions/{sid}/end"), &s, None))
        .await;
    assert_eq!(end2.body, end.body, "end is idempotent");

    let after = t.get("/v1/courses/test-th", &s).await;
    contract().assert_schema("CourseDetail", &after.body);
    let l1 = lesson(&after.body, "test-th-1");
    assert_eq!(l1["status"], "completed");
    assert_eq!(l1["best_score_0_100"], 62);
    assert!(l1["completed_at"].is_string());
    assert_eq!(lesson(&after.body, "test-th-2")["status"], "available");
    assert_eq!(after.body["progress_0_1"], 0.2);
    assert_eq!(after.body["next_lesson_id"], "test-th-2");
    // With history, For you becomes the recommendation.
    let list = t.get("/v1/courses", &s).await;
    assert_eq!(list.body["courses"][1]["recommended"], true);
    assert_eq!(list.body["courses"][0]["recommended"], false);

    // A second session the same day does not grow the streak.
    let r2 = t.send(post("/v1/lessons/test-th-2/start", &s, None)).await;
    assert_eq!(r2.status, StatusCode::CREATED, "{:#}", r2.body);
    let sid2 = r2.body["session_id"].as_str().unwrap().to_owned();
    play(&t, &s, &sid2, false).await;
    let end = t
        .send(post(&format!("/v1/sessions/{sid2}/end"), &s, None))
        .await;
    assert_eq!(
        end.body["streak"],
        json!({"before_days": 1, "after_days": 1, "increased": false})
    );
    // Ordinary sessions carry `lesson: null`.
    let plain = t
        .json(
            Method::POST,
            "/v1/sessions",
            Some(&s),
            json!({"kind": "practice"}),
        )
        .await;
    assert_eq!(plain.status, StatusCode::CREATED, "{:#}", plain.body);
    assert_eq!(plain.body["lesson"], Value::Null);

    // Another learner cannot drive this learner's lesson session.
    let other = t.register("other-courses@example.com").await;
    t.get(&format!("/v1/sessions/{sid}"), &other)
        .await
        .assert_problem(404, "not_found");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn ending_a_lesson_early_does_not_complete_it(pool: PgPool) {
    let (t, s, _) = setup(&pool).await;
    let r = t.send(post("/v1/lessons/test-th-1/start", &s, None)).await;
    let sid = r.body["session_id"].as_str().unwrap().to_owned();
    let n = t.get(&format!("/v1/sessions/{sid}/next"), &s).await;
    record(&t, &s, n.body["choice"]["item_id"].as_str().unwrap(), &sid).await;
    let end = t
        .send(post(&format!("/v1/sessions/{sid}/end"), &s, None))
        .await;
    assert_eq!(end.body["lesson"]["completed"], false);
    assert_eq!(end.body["lesson"]["course_progress_after_0_1"], 0.0);
    assert_eq!(end.body["lesson"]["next_lesson_id"], "test-th-1");
    let c = t.get("/v1/courses/test-th", &s).await;
    assert_eq!(lesson(&c.body, "test-th-1")["status"], "in_progress");
    assert_eq!(lesson(&c.body, "test-th-1")["best_score_0_100"], 62);
    assert_eq!(lesson(&c.body, "test-th-2")["status"], "locked");
}

/// One scored attempt inserted directly (with phone verdicts), `hours` ago.
async fn insert_attempt(
    pool: &PgPool,
    user: Uuid,
    item: Uuid,
    overall: i16,
    errors: i16,
    hours: i32,
) {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO attempts (id, user_id, item_id, status, scored_at, created_at)
         VALUES ($1, $2, $3, 'scored', now() - make_interval(hours => $4), now() - make_interval(hours => $4))",
    )
    .bind(id)
    .bind(user)
    .bind(item)
    .bind(hours)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO attempt_results (attempt_id, result, overall_score, model_version)
         VALUES ($1, jsonb_build_object('attempt_id', $1::text, 'overall_0_100', $2::int, 'model_version', 'm'), $2, 'm')",
    )
    .bind(id)
    .bind(overall)
    .execute(pool)
    .await
    .unwrap();
    for i in 0..4i16 {
        let bad = i < errors;
        sqlx::query(
            "INSERT INTO phone_results (attempt_id, user_id, skill_id, word_index, phone_index, expected,
                                        recognized, score, gop, confidence, error)
             VALUES ($1, $2, 'phone:TH', 0, $3, 'TH', $4, $5, -1.0, 0.9, $6)",
        )
        .bind(id)
        .bind(user)
        .bind(i)
        .bind(if bad { "S" } else { "TH" })
        .bind(if bad { 15i16 } else { 90 })
        .bind(bad.then_some("substitution"))
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn item_id(pool: &PgPool, cid: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM items WHERE content_id = $1")
        .bind(cid)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn practice_words_rank_bad_attempts_first(pool: PgPool) {
    let (t, s, _) = setup(&pool).await;
    // A new learner: suggestions only, ordered deterministically.
    let fresh = t.get("/v1/me/practice-words?limit=5", &s).await;
    assert_eq!(fresh.status, StatusCode::OK, "{:#}", fresh.body);
    contract().assert_schema("PracticeWordList", &fresh.body);
    let words = fresh.body["words"].as_array().unwrap();
    assert_eq!(words.len(), 5);
    assert!(
        words
            .iter()
            .all(|w| w["reason"] == "new_word" && w["attempts"] == 0)
    );

    let bad = item_id(&pool, "w-t3-2").await;
    let good = item_id(&pool, "w-t3-3").await;
    let worse = item_id(&pool, "w-t3-4").await;
    insert_attempt(&pool, s.user_id, bad, 25, 3, 2).await;
    insert_attempt(&pool, s.user_id, bad, 30, 2, 1).await;
    insert_attempt(&pool, s.user_id, worse, 10, 4, 3).await;
    insert_attempt(&pool, s.user_id, worse, 12, 4, 2).await;
    insert_attempt(&pool, s.user_id, worse, 15, 4, 1).await;
    insert_attempt(&pool, s.user_id, good, 97, 0, 1).await;

    let r = t.get("/v1/me/practice-words?limit=50", &s).await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    contract().assert_schema("PracticeWordList", &r.body);
    let words = r.body["words"].as_array().unwrap();
    let pos = |id: Uuid| {
        words
            .iter()
            .position(|w| w["item_id"] == id.to_string())
            .unwrap()
    };
    assert_eq!(pos(worse), 0, "{words:#?}");
    assert_eq!(pos(bad), 1);
    assert_eq!(words[0]["reason"], "recent_misses");
    assert_eq!(words[0]["attempts"], 3);
    assert_eq!(words[0]["weak_phones"], json!(["TH"]));
    assert!(words[0]["last_practiced_at"].is_string());
    let first_new = words.iter().position(|w| w["attempts"] == 0).unwrap();
    assert!(
        pos(good) > first_new,
        "a well-said word ranks below new ones"
    );
    let w0 = words[0]["weakness_0_1"].as_f64().unwrap();
    let w1 = words[1]["weakness_0_1"].as_f64().unwrap();
    assert!(w0 >= w1);
    // Same answer twice (deterministic).
    let again = t.get("/v1/me/practice-words?limit=50", &s).await;
    assert_eq!(again.body, r.body);
    t.get("/v1/me/practice-words?limit=0", &s)
        .await
        .assert_problem(400, "bad_request");
    t.get("/v1/me/practice-words?limit=51", &s)
        .await
        .assert_problem(400, "bad_request");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn for_you_always_offers_a_next_lesson(pool: PgPool) {
    let (t, s, _) = setup(&pool).await;
    for n in 1..=2u32 {
        let c = t.get("/v1/courses/for-you", &s).await;
        assert_eq!(c.status, StatusCode::OK, "{:#}", c.body);
        contract().assert_schema("CourseDetail", &c.body);
        let next = format!("for-you-{n}");
        assert_eq!(c.body["next_lesson_id"], next.as_str());
        assert_eq!(c.body["lesson_count"], 5);
        assert_eq!(lesson(&c.body, &next)["status"], "available");
        assert_eq!(
            lesson(&c.body, &next)["title_key"],
            "course.for_you.lesson.title"
        );
        assert_eq!(c.body["skills"].as_array().unwrap().len(), 2);
        // Later lessons are locked.
        t.send(post(
            &format!("/v1/lessons/for-you-{}/start", n + 1),
            &s,
            None,
        ))
        .await
        .assert_problem(409, "invalid_state");

        let r = t
            .send(post(&format!("/v1/lessons/{next}/start"), &s, None))
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
        assert_eq!(r.body["lesson"]["course_id"], "for-you");
        assert_eq!(r.body["lesson"]["index"], n);
        assert_eq!(r.body["lesson"]["item_count"], 8);
        let sid = r.body["session_id"].as_str().unwrap().to_owned();
        // Score the first item, skip the rest: still completed (all answered, one scored).
        let served = play(&t, &s, &sid, true).await;
        assert_eq!(served.len(), 8);
        let end = t
            .send(post(&format!("/v1/sessions/{sid}/end"), &s, None))
            .await;
        contract().assert_schema("SessionSummary", &end.body);
        assert_eq!(end.body["lesson"]["completed"], true);
        assert_eq!(
            end.body["lesson"]["next_lesson_id"],
            format!("for-you-{}", n + 1).as_str()
        );
        assert_eq!(
            end.body["lesson"]["course_progress_after_0_1"],
            f64::from(n) / 5.0
        );
    }
    let list = t.get("/v1/courses", &s).await;
    let fy = &list.body["courses"][1];
    assert_eq!(fy["lessons_completed"], 2);
    assert_eq!(fy["next_lesson_id"], "for-you-3");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn items_without_reference_audio_are_never_served(pool: PgPool) {
    let (t, s, _) = setup(&pool).await;
    let silent = item_id(&pool, "w-t1-3").await;
    sqlx::query("DELETE FROM item_audio WHERE item_id = $1")
        .bind(silent)
        .execute(&pool)
        .await
        .unwrap();
    t.state.core.reload_item_bank().await;
    let c = t.get("/v1/courses/test-th", &s).await;
    assert_eq!(
        lesson(&c.body, "test-th-1")["item_count"],
        PER_LESSON - 1 + 2
    );
    let r = t.send(post("/v1/lessons/test-th-1/start", &s, None)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    assert_eq!(r.body["lesson"]["item_count"], PER_LESSON - 1 + 2);
    let sid = r.body["session_id"].as_str().unwrap().to_owned();
    let served = play(&t, &s, &sid, true).await;
    assert!(!served.contains(&silent.to_string()));
    let fy = t.send(post("/v1/lessons/for-you-1/start", &s, None)).await;
    let fsid = fy.body["session_id"].as_str().unwrap().to_owned();
    assert!(
        !play(&t, &s, &fsid, true)
            .await
            .contains(&silent.to_string())
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn completing_a_course_suggests_the_next_one(pool: PgPool) {
    let (t, s, _) = setup_with(&pool, catalog_with(true)).await;
    for l in 1..LESSONS {
        sqlx::query(
            "INSERT INTO lesson_progress (user_id, course_id, lesson_id, status, best_score, attempts, completed_at, updated_at)
             VALUES ($1, 'test-th', $2, 'completed', 70, 1, now() - interval '1 day', now() - interval '1 day')",
        )
        .bind(s.user_id)
        .bind(format!("test-th-{l}"))
        .execute(&pool)
        .await
        .unwrap();
    }
    let before = t.get("/v1/courses", &s).await;
    contract().assert_schema("CourseList", &before.body);
    assert_eq!(before.body["courses"][0]["status"], "in_progress");
    assert_eq!(before.body["courses"][1]["id"], "test-ih");
    assert_eq!(before.body["courses"][1]["status"], "not_started");
    let r = t
        .send(post(
            &format!("/v1/lessons/test-th-{LESSONS}/start"),
            &s,
            None,
        ))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    let sid = r.body["session_id"].as_str().unwrap().to_owned();
    play(&t, &s, &sid, false).await;
    let end = t
        .send(post(&format!("/v1/sessions/{sid}/end"), &s, None))
        .await;
    contract().assert_schema("SessionSummary", &end.body);
    let l = &end.body["lesson"];
    assert_eq!(l["completed"], true);
    assert_eq!(l["course_progress_after_0_1"], 1.0);
    assert_eq!(l["next_lesson_id"], Value::Null);
    assert_eq!(l["next_course_id"], "test-ih");
    let after = t.get("/v1/courses", &s).await;
    let th = &after.body["courses"][0];
    assert_eq!(th["status"], "completed");
    assert_eq!(th["next_lesson_id"], Value::Null);
    // The latest activity is the lesson just finished (newer than the seeded rows).
    let last = th["last_activity_at"].as_str().unwrap();
    assert!(
        last > before.body["courses"][0]["last_activity_at"]
            .as_str()
            .unwrap()
    );
    // Replaying a lesson of a completed course does not suggest a course again.
    let r = t.send(post("/v1/lessons/test-th-1/start", &s, None)).await;
    let sid = r.body["session_id"].as_str().unwrap().to_owned();
    play(&t, &s, &sid, true).await;
    let end = t
        .send(post(&format!("/v1/sessions/{sid}/end"), &s, None))
        .await;
    assert_eq!(end.body["lesson"]["next_course_id"], Value::Null);
}

/// Scores every take 0: nothing of the phrase was recognised.
struct ZeroScorer;

#[async_trait::async_trait]
impl Scorer for ZeroScorer {
    async fn score(&self, input: ScoreInput) -> Result<ScoringResult, ScoringFailure> {
        let mut r = sample_result(input.attempt_id, &input.target_text);
        r.overall_0_100 = 0;
        Ok(r)
    }
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn lesson_with_no_progress_is_not_done_and_gives_no_streak(pool: PgPool) {
    let t = app(
        pool.clone(),
        Opts {
            courses: Some(catalog()),
            scorer: std::sync::Arc::new(ZeroScorer),
            ..Opts::default()
        },
    );
    seed_bank(&pool).await;
    t.state.core.reload_item_bank().await;
    let s = t.register("zero@example.com").await;
    grant_plus(&pool, s.user_id).await;
    let r = t.send(post("/v1/lessons/test-th-1/start", &s, None)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    let sid = r.body["session_id"].as_str().unwrap().to_owned();
    play(&t, &s, &sid, false).await;
    let end = t
        .send(post(&format!("/v1/sessions/{sid}/end"), &s, None))
        .await;
    assert_eq!(end.status, StatusCode::OK, "{:#}", end.body);
    contract().assert_schema("SessionSummary", &end.body);
    assert_eq!(end.body["lesson"]["completed"], false);
    assert_eq!(end.body["lesson"]["score_0_100"], 0);
    assert_eq!(
        end.body["streak"],
        json!({"before_days": 0, "after_days": 0, "increased": false})
    );
    let after = t.get("/v1/courses/test-th", &s).await;
    assert_ne!(lesson(&after.body, "test-th-1")["status"], "completed");
    assert_eq!(lesson(&after.body, "test-th-2")["status"], "locked");
    assert_eq!(after.body["next_lesson_id"], "test-th-1");
}

/// FIX-020: a learner whose goal is `healthcare` gets the goal course recommended and its words first.
#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn goal_course_is_recommended_and_its_words_come_first(pool: PgPool) {
    let mut y = String::from("courses:\n");
    y.push_str(&course_yaml("test-th", "phone:TH", "t"));
    y.push_str(&course_yaml("test-care", "phone:IH", "z").replacen(
        "    skills:",
        "    goals: [healthcare]\n    skills:",
        1,
    ));
    let cat = CourseCatalog::parse(&[&y]).expect("test catalog");
    for l in 1..=LESSONS {
        for i in 1..=PER_LESSON {
            seed_item(
                &pool,
                &format!("w-z{l}-{i}"),
                "word",
                "sit",
                &["phone:IH"],
                &["ja"],
            )
            .await;
        }
    }
    let (t, s, _) = setup_with(&pool, cat).await;

    // No goal: the usual skill-based pick, and the words are not the course's.
    let first = |body: &Value| body["words"][0]["content_id"].as_str().unwrap().to_owned();
    let plain = t.get("/v1/me/practice-words?limit=5", &s).await;
    assert_eq!(plain.status, StatusCode::OK, "{:#}", plain.body);
    assert!(!first(&plain.body).starts_with("w-z1-"), "{:#}", plain.body);

    sqlx::query("UPDATE user_profiles SET goals = ARRAY['healthcare'] WHERE user_id = $1")
        .bind(s.user_id)
        .execute(&pool)
        .await
        .unwrap();
    let list = t.get("/v1/courses", &s).await;
    assert_eq!(list.status, StatusCode::OK, "{:#}", list.body);
    contract().assert_schema("CourseList", &list.body);
    let rec: Vec<&str> = list.body["courses"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["recommended"] == true)
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(rec, ["test-care"]);

    // Day-1 words: the course's own words, in lesson order.
    let words = t.get("/v1/me/practice-words?limit=6", &s).await;
    assert_eq!(words.status, StatusCode::OK, "{:#}", words.body);
    let ids: Vec<&str> = words.body["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["content_id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["w-z1-1", "w-z1-2", "w-z1-3", "w-z1-4", "w-z1-5", "w-z1-6"]
    );
}
