//! In-process gRPC tests of `FreeSpeech` (unary, streaming, auth, errors).

use std::sync::Arc;

use clearspeak_asr::FakeAsr;
use clearspeak_proto::freespeech::v1 as pb;
use pb::free_speech_client::FreeSpeechClient;
use tonic::Code;

use crate::grpc::FreeSpeechService;
use crate::pipeline::Pipeline;
use crate::pipeline_tests::{Answer, FakeScorer, PHRASES};
use crate::proto::{result_from_proto, result_to_proto};

const ATTEMPT: &str = "6f1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f10";

fn pcm(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
        .collect()
}

fn answer(phrases: usize) -> Answer {
    let mut a = Answer::default();
    a.gap(300);
    for i in 0..phrases {
        a.phrase(PHRASES[i % PHRASES.len()]);
    }
    a
}

async fn serve(svc: FreeSpeechService, secret: Option<&str>) -> String {
    let incoming =
        tonic::transport::server::TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = incoming.local_addr().unwrap();
    tokio::spawn(
        tonic::transport::Server::builder()
            .add_service(svc.into_authenticated_server(secret.map(str::to_owned)))
            .serve_with_incoming(incoming),
    );
    format!("http://{addr}")
}

fn service(a: &Answer) -> FreeSpeechService {
    let p = Pipeline::new(
        Arc::new(FakeAsr::with_words(a.words.clone())),
        Arc::new(FakeScorer::new()),
    );
    FreeSpeechService::new(Arc::new(p), None)
}

fn authed<T>(mut r: tonic::Request<T>) -> tonic::Request<T> {
    r.metadata_mut()
        .insert("authorization", "Bearer s3cret".parse().unwrap());
    r
}

#[tokio::test]
async fn unary_scores_and_round_trips_through_the_domain() {
    let a = answer(6);
    let url = serve(service(&a), Some("s3cret")).await;
    let mut c = FreeSpeechClient::connect(url).await.unwrap();
    let req = pb::FreeSpeechRequest {
        attempt_id: ATTEMPT.into(),
        audio: Some(pb::free_speech_request::Audio::Pcm16Mono16k(
            pcm(&a.samples),
        )),
        task: pb::FreeSpeechTask::PictureDescription as i32,
        l1: "ja".into(),
        target_accent: 0,
        hint: "Describe the picture.".into(),
    };
    let e = c.score_free_speech(req.clone()).await.unwrap_err();
    assert_eq!(e.code(), Code::Unauthenticated);
    let r = c
        .score_free_speech(authed(tonic::Request::new(req)))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(r.attempt_id, ATTEMPT);
    assert_eq!(r.task, pb::FreeSpeechTask::PictureDescription as i32);
    assert_eq!(r.words.len(), 30);
    assert!(r.words.iter().all(|w| w.score.is_some()));
    assert!(!r.is_partial && r.overall_0_100.is_some());
    let d = result_from_proto(&r).unwrap();
    assert_eq!(result_to_proto(&d), r);
}

#[tokio::test]
async fn streaming_sends_partials_then_one_final() {
    let a = answer(12);
    let url = serve(service(&a), None).await;
    let mut c = FreeSpeechClient::connect(url).await.unwrap();
    let mut msgs = vec![pb::FreeSpeechStreamRequest {
        msg: Some(pb::free_speech_stream_request::Msg::Config(
            pb::StreamConfig {
                attempt_id: ATTEMPT.into(),
                task: pb::FreeSpeechTask::OpenQuestion as i32,
                l1: "zh".into(),
                target_accent: 0,
                hint: String::new(),
                max_duration_ms: 0,
            },
        )),
    }];
    for chunk in pcm(&a.samples).chunks(64 * 1024) {
        msgs.push(pb::FreeSpeechStreamRequest {
            msg: Some(pb::free_speech_stream_request::Msg::Pcm16Mono16k(
                chunk.to_vec(),
            )),
        });
    }
    msgs.push(pb::FreeSpeechStreamRequest {
        msg: Some(pb::free_speech_stream_request::Msg::EndOfSpeech(true)),
    });
    // Paced like a live client (a burst would be drained in one go).
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::spawn(async move {
        for m in msgs {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            if tx.send(m).await.is_err() {
                return;
            }
        }
    });
    let mut out = c
        .stream_free_speech(tokio_stream::wrappers::ReceiverStream::new(rx))
        .await
        .unwrap()
        .into_inner();
    let (mut partials, mut finals) = (0, Vec::new());
    while let Some(u) = out.message().await.unwrap() {
        match u.update.unwrap() {
            pb::free_speech_update::Update::Partial(p) => {
                assert!(finals.is_empty() && p.is_partial);
                partials += 1;
            }
            pb::free_speech_update::Update::FinalResult(f) => finals.push((f, u.processed_ms)),
        }
    }
    assert!(partials >= 2, "{partials}");
    assert_eq!(finals.len(), 1);
    let (f, processed) = &finals[0];
    assert_eq!(f.words.len(), 60);
    assert!(!f.is_partial);
    assert_eq!(*processed, f.duration_ms);
}

#[tokio::test]
async fn bad_requests_and_missing_asr() {
    let a = answer(1);
    let url = serve(service(&a), None).await;
    let mut c = FreeSpeechClient::connect(url).await.unwrap();
    let base = pb::FreeSpeechRequest {
        attempt_id: ATTEMPT.into(),
        audio: Some(pb::free_speech_request::Audio::Pcm16Mono16k(
            pcm(&a.samples),
        )),
        ..Default::default()
    };
    let too_long = pb::FreeSpeechRequest {
        audio: Some(pb::free_speech_request::Audio::Pcm16Mono16k(
            vec![0; 91 * 32_000],
        )),
        ..base.clone()
    };
    let e = c.score_free_speech(too_long).await.unwrap_err();
    assert_eq!(e.code(), Code::InvalidArgument);
    assert!(e.message().starts_with("audio_too_long"));
    let bad_id = pb::FreeSpeechRequest {
        attempt_id: "nope".into(),
        ..base.clone()
    };
    assert_eq!(
        c.score_free_speech(bad_id).await.unwrap_err().code(),
        Code::InvalidArgument
    );
    let key = pb::FreeSpeechRequest {
        audio: Some(pb::free_speech_request::Audio::AudioKey("audio/x".into())),
        ..base.clone()
    };
    assert_eq!(
        c.score_free_speech(key).await.unwrap_err().code(),
        Code::FailedPrecondition
    );
    // A stream must start with its config.
    let s = c
        .stream_free_speech(tokio_stream::iter(vec![pb::FreeSpeechStreamRequest {
            msg: Some(pb::free_speech_stream_request::Msg::EndOfSpeech(true)),
        }]))
        .await
        .unwrap_err();
    assert_eq!(s.code(), Code::InvalidArgument);

    let url = serve(FreeSpeechService::unavailable("model missing"), None).await;
    let mut c = FreeSpeechClient::connect(url).await.unwrap();
    let e = c.score_free_speech(base).await.unwrap_err();
    assert_eq!(e.code(), Code::Unavailable);
    assert!(e.message().starts_with("asr_unavailable"));
}
