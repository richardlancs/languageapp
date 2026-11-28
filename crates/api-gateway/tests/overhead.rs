//! Orchestration overhead: time spent in the gateway for one attempt, from the
//! multipart request entering the router to the `attempt.result` frame on the
//! learner's hub channel, minus the scoring call and the audio decode.
//!
//! Uses the fake scoring gRPC server over loopback; Postgres is real.
//! Target: p95 < 100 ms. Run with `--nocapture` to see the numbers.

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clearspeak_api_gateway::adapters::GrpcScorer;
use clearspeak_core::fakes::PassthroughAudio;
use clearspeak_core::ports::{
    AudioNormaliser, AudioRejection, NormalisedAudio, ScoreInput, Scorer, ScoringFailure,
};
use clearspeak_domain::ScoringResult;
use common::fake_grpc::{self, Behaviour};
use common::{Opts, TestApp, app, seed_item};
use sqlx::PgPool;

struct TimedScorer {
    inner: GrpcScorer,
    last_ns: AtomicU64,
}

#[async_trait::async_trait]
impl Scorer for TimedScorer {
    async fn score(&self, input: ScoreInput) -> Result<ScoringResult, ScoringFailure> {
        let t = Instant::now();
        let r = self.inner.score(input).await;
        self.last_ns
            .store(t.elapsed().as_nanos() as u64, Ordering::SeqCst);
        r
    }
}

struct TimedAudio {
    last_ns: AtomicU64,
}

impl AudioNormaliser for TimedAudio {
    fn normalise(&self, bytes: &[u8], ct: &str) -> Result<NormalisedAudio, AudioRejection> {
        let t = Instant::now();
        let r = PassthroughAudio.normalise(bytes, ct);
        self.last_ns
            .store(t.elapsed().as_nanos() as u64, Ordering::SeqCst);
        r
    }
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    let i = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[i]
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn orchestration_overhead_p95_under_100ms(pool: PgPool) {
    let (addr, _) = fake_grpc::start(Behaviour::Ok).await;
    let scorer = Arc::new(TimedScorer {
        inner: GrpcScorer::new(&addr.to_string(), Duration::from_millis(1500)).unwrap(),
        last_ns: AtomicU64::new(0),
    });
    let audio = Arc::new(TimedAudio {
        last_ns: AtomicU64::new(0),
    });
    let t = app(
        pool.clone(),
        Opts {
            scorer: scorer.clone(),
            audio: audio.clone(),
            ..Opts::default()
        },
    );
    let item = seed_item(
        &pool,
        "s-th-0001",
        "sentence",
        "I think this is the thing",
        &["phone:TH"],
        &["ja"],
    )
    .await;
    let s = t.register("bench@example.com").await;
    common::grant_plus(&pool, s.user_id).await;
    // ~4 s of 16 kHz PCM16, the size of a typical sentence attempt.
    let clip = vec![7u8; 4 * 16_000 * 2];

    let samples = Mutex::new(Vec::new());
    let (warmup, n) = (20, 300);
    for i in 0..warmup + n {
        let mut rx = t.state.hub.subscribe(s.user_id);
        let start = Instant::now();
        let r = t
            .multipart_attempt(&s, item, &clip, "audio/webm", None)
            .await;
        assert_eq!(r.status.as_u16(), 202, "{:#}", r.body);
        let id = r.body["attempt_id"].as_str().unwrap().to_owned();
        let frames = TestApp::wait_done(&mut rx, &id).await;
        let total = start.elapsed();
        assert_eq!(frames.last().unwrap()["type"], "attempt.result");
        let excluded = Duration::from_nanos(
            scorer.last_ns.load(Ordering::SeqCst) + audio.last_ns.load(Ordering::SeqCst),
        );
        if i >= warmup {
            samples
                .lock()
                .unwrap()
                .push((total.saturating_sub(excluded)).as_secs_f64() * 1000.0);
        }
    }
    let mut v = samples.into_inner().unwrap();
    v.sort_by(f64::total_cmp);
    let (p50, p95, p99, max) = (pct(&v, 0.50), pct(&v, 0.95), pct(&v, 0.99), v[v.len() - 1]);
    println!(
        "orchestration overhead over {n} attempts (ms, excl. scoring call + decode): p50={p50:.2} p95={p95:.2} p99={p99:.2} max={max:.2}"
    );
    assert!(p95 < 100.0, "p95 {p95:.2} ms >= 100 ms");
}
