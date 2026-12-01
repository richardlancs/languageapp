//! A fake scoring gRPC server (`clearspeak.scoring.v1.Scoring`).

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use clearspeak_proto::scoring::v1 as pb;
use tokio_stream::wrappers::TcpListenerStream;

#[derive(Debug, Clone, Copy)]
pub enum Behaviour {
    Ok,
    Sleep(Duration),
    Unavailable,
}

pub struct FakeScoring {
    pub behaviour: Behaviour,
    pub calls: Arc<AtomicU64>,
}

#[tonic::async_trait]
impl pb::scoring_server::Scoring for FakeScoring {
    async fn score(
        &self,
        req: tonic::Request<pb::ScoreRequest>,
    ) -> Result<tonic::Response<pb::ScoringResult>, tonic::Status> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        match self.behaviour {
            Behaviour::Ok => {}
            Behaviour::Sleep(d) => tokio::time::sleep(d).await,
            Behaviour::Unavailable => return Err(tonic::Status::unavailable("model not loaded")),
        }
        let r = req.into_inner();
        if !matches!(r.audio, Some(pb::score_request::Audio::Pcm16Mono16k(ref b)) if !b.is_empty())
        {
            return Err(tonic::Status::invalid_argument("no audio"));
        }
        let words = r
            .target_text
            .split_whitespace()
            .filter(|w| *w != "/")
            .enumerate()
            .map(|(i, w)| {
                let start = i as u32 * 400;
                pb::WordScore {
                    text: w.to_owned(),
                    start_ms: start,
                    end_ms: start + 400,
                    score_0_100: 62,
                    stress: None,
                    phones: vec![
                        pb::PhoneScore {
                            expected: "TH".into(),
                            recognized: Some("S".into()),
                            start_ms: start,
                            end_ms: start + 200,
                            gop: -3.25,
                            score_0_100: 18,
                            error: pb::PhoneError::Substitution as i32,
                            confidence: 0.88,
                            level: None,
                            p_accented: None,
                            p_wrong: None,
                        },
                        pb::PhoneScore {
                            expected: "K".into(),
                            recognized: None,
                            start_ms: start + 200,
                            end_ms: start + 400,
                            gop: -5.0,
                            score_0_100: 5,
                            error: pb::PhoneError::Deletion as i32,
                            confidence: 0.62,
                            level: None,
                            p_accented: None,
                            p_wrong: None,
                        },
                    ],
                }
            })
            .collect();
        Ok(tonic::Response::new(pb::ScoringResult {
            attempt_id: r.attempt_id,
            model_version: "fake-grpc-1".into(),
            audio_quality: Some(pb::AudioQuality {
                snr_db: 24.5,
                clipped: false,
                too_short: false,
            }),
            words,
            prosody: None,
            overall_0_100: 62,
            prosody_detail: None,
            utterance_check: None,
            strictness: None,
        }))
    }
}

/// Start the fake on a random port. Returns its address and a call counter.
pub async fn start(behaviour: Behaviour) -> (SocketAddr, Arc<AtomicU64>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicU64::new(0));
    let svc = pb::scoring_server::ScoringServer::new(FakeScoring {
        behaviour,
        calls: calls.clone(),
    });
    tokio::spawn(async move {
        tonic::transport::Server::builder()
            .add_service(svc)
            .serve_with_incoming(TcpListenerStream::new(listener))
            .await
            .unwrap();
    });
    (addr, calls)
}
