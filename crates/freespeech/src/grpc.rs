//! The `clearspeak.freespeech.v1.FreeSpeech` gRPC service, served by the
//! scoring binary next to `clearspeak.scoring.v1.Scoring` on
//! `SCORING_GRPC_ADDR`.
//!
//! Status codes: `UNAVAILABLE` with a message starting `asr_unavailable` when
//! the ASR is off, not built in or its model is missing (the gateway answers
//! `503 asr_unavailable`), `UNAVAILABLE` `scoring_unavailable` when the
//! read-speech scorer fails, `DEADLINE_EXCEEDED` on timeouts,
//! `INVALID_ARGUMENT` for bad requests (`audio_too_long` above 90 s),
//! `UNAUTHENTICATED` without the shared secret when one is set.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use clearspeak_asr::AsrError;
use clearspeak_domain::MAX_FREE_SPEECH_MS;
use clearspeak_proto::freespeech::v1 as pb;
use clearspeak_speech::audio;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::service::Interceptor;
use tonic::service::interceptor::InterceptedService;
use tonic::{Request, Response, Status, Streaming};

use crate::FreeSpeechError;
use crate::audio_source::{AudioFetch, FetchError};
use crate::backend::SegmentScorer;
use crate::pipeline::{Meta, Pipeline};
use crate::proto::{accent_from_proto, result_to_proto, task_from_proto};
use crate::stream::StreamSession;

/// Largest unary request (90 s of PCM16 is 2.9 MB).
pub const MAX_REQUEST_BYTES: usize = 8 * 1024 * 1024;
/// Largest PCM chunk on the stream.
pub const MAX_STREAM_CHUNK_BYTES: usize = 64 * 1024;

/// The service.
#[derive(Clone)]
pub struct FreeSpeechService {
    pipeline: Result<Arc<Pipeline>, String>,
    audio: Option<Arc<dyn AudioFetch>>,
}

impl std::fmt::Debug for FreeSpeechService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FreeSpeechService")
            .field("pipeline", &self.pipeline)
            .field("audio", &self.audio.is_some())
            .finish()
    }
}

impl FreeSpeechService {
    /// Serve `pipeline`, fetching `audio_key` requests from `audio`.
    pub fn new(pipeline: Arc<Pipeline>, audio: Option<Arc<dyn AudioFetch>>) -> Self {
        Self {
            pipeline: Ok(pipeline),
            audio,
        }
    }

    /// A service that answers every call `UNAVAILABLE asr_unavailable: <why>`.
    pub fn unavailable(why: impl Into<String>) -> Self {
        Self {
            pipeline: Err(why.into()),
            audio: None,
        }
    }

    /// Build from the environment (final results carry an intelligibility score from
    /// `INTELLIGIBILITY_MODEL_PATH`, default the shipped model): the ASR from `ASR_PROVIDER` (see
    /// `clearspeak_asr::from_env`) over `scorer`, audio from
    /// [`crate::audio_source::from_env`]. ASR problems do not stop the binary:
    /// the service then answers `asr_unavailable` and read-speech scoring keeps
    /// working.
    pub fn from_env(scorer: Arc<dyn SegmentScorer>) -> Self {
        let audio = match crate::audio_source::from_env() {
            Ok(a) => a,
            Err(e) => {
                tracing::warn!(error = %e, "free-speech audio source unavailable");
                None
            }
        };
        match clearspeak_asr::from_env() {
            Ok(Some(asr)) => {
                tracing::info!(
                    asr = asr.name(),
                    version = asr.model_version(),
                    "free-speech ASR ready"
                );
                Self::new(
                    Arc::new(
                        Pipeline::new(asr, scorer).with_intelligibility(intelligibility_from_env()),
                    ),
                    audio,
                )
            }
            Ok(None) => {
                tracing::warn!("ASR_PROVIDER=off: free speech answers asr_unavailable");
                Self::unavailable("ASR_PROVIDER=off")
            }
            Err(e) => {
                tracing::warn!(error = %e, "free-speech ASR unavailable");
                Self::unavailable(e.to_string())
            }
        }
    }

    /// Wrap in the generated server; with `secret`, every call needs
    /// `authorization: Bearer <secret>`.
    pub fn into_authenticated_server(
        self,
        secret: Option<String>,
    ) -> InterceptedService<pb::free_speech_server::FreeSpeechServer<Self>, SharedSecret> {
        InterceptedService::new(
            pb::free_speech_server::FreeSpeechServer::new(self)
                .max_decoding_message_size(MAX_REQUEST_BYTES),
            SharedSecret::new(secret),
        )
    }

    fn pipeline(&self) -> Result<Arc<Pipeline>, Status> {
        self.pipeline
            .clone()
            .map_err(|why| Status::unavailable(format!("asr_unavailable: {why}")))
    }

    async fn samples(
        &self,
        audio: Option<pb::free_speech_request::Audio>,
    ) -> Result<Vec<f32>, Status> {
        let samples = match audio {
            Some(pb::free_speech_request::Audio::Pcm16Mono16k(b)) => {
                audio::decode_pcm16_le(&b).map_err(|e| Status::invalid_argument(e.to_string()))?
            }
            Some(pb::free_speech_request::Audio::AudioKey(key)) => {
                let src = self.audio.as_ref().ok_or_else(|| {
                    Status::failed_precondition("audio_key given but no audio source is configured")
                })?;
                let bytes = src.fetch(&key).await.map_err(|e| match e {
                    FetchError::NotFound(_) => Status::not_found(e.to_string()),
                    FetchError::InvalidKey(_) => Status::invalid_argument(e.to_string()),
                    FetchError::Unavailable(_) => Status::unavailable(e.to_string()),
                })?;
                audio::decode_wav(&bytes).map_err(|e| Status::invalid_argument(e.to_string()))?
            }
            None => return Err(Status::invalid_argument("no audio in request")),
        };
        if samples.len() > MAX_FREE_SPEECH_MS as usize * 16 {
            return Err(Status::invalid_argument(format!(
                "audio_too_long: free-speech answers are limited to {} s",
                MAX_FREE_SPEECH_MS / 1000
            )));
        }
        Ok(samples)
    }
}

/// Map a pipeline error to a status.
pub fn status_of(e: &FreeSpeechError) -> Status {
    match e {
        FreeSpeechError::Asr(AsrError::Timeout) | FreeSpeechError::Timeout => {
            Status::deadline_exceeded(e.to_string())
        }
        FreeSpeechError::Asr(a) => Status::unavailable(format!("asr_unavailable: {a}")),
        FreeSpeechError::Scoring(m) => Status::unavailable(format!("scoring_unavailable: {m}")),
    }
}

fn parse_attempt(id: &str) -> Result<uuid::Uuid, Status> {
    id.parse()
        .map_err(|_| Status::invalid_argument(format!("attempt_id {id:?} is not a UUID")))
}

/// Parse a `grpc-timeout` header value (`"1500m"`, `"2S"`, ...).
pub fn parse_grpc_timeout(v: &str) -> Option<Duration> {
    if v.len() < 2 || v.len() > 9 {
        return None;
    }
    let (num, unit) = v.split_at(v.len() - 1);
    let n: u64 = num.parse().ok()?;
    Some(match unit {
        "H" => Duration::from_secs(n.checked_mul(3600)?),
        "M" => Duration::from_secs(n.checked_mul(60)?),
        "S" => Duration::from_secs(n),
        "m" => Duration::from_millis(n),
        "u" => Duration::from_micros(n),
        "n" => Duration::from_nanos(n),
        _ => return None,
    })
}

/// Response stream of `StreamFreeSpeech`.
pub type UpdateStream =
    Pin<Box<dyn tokio_stream::Stream<Item = Result<pb::FreeSpeechUpdate, Status>> + Send>>;

enum Inbound {
    Audio(Vec<f32>),
    End,
    Abort(Status),
}

#[tonic::async_trait]
impl pb::free_speech_server::FreeSpeech for FreeSpeechService {
    async fn score_free_speech(
        &self,
        request: Request<pb::FreeSpeechRequest>,
    ) -> Result<Response<pb::FreeSpeechResult>, Status> {
        let deadline = request
            .metadata()
            .get("grpc-timeout")
            .and_then(|v| v.to_str().ok())
            .and_then(parse_grpc_timeout);
        let pipeline = self.pipeline()?;
        let req = request.into_inner();
        let attempt_id = parse_attempt(&req.attempt_id)?;
        let samples = self.samples(req.audio).await?;
        let meta = Meta {
            attempt_id,
            task: task_from_proto(req.task),
            l1: Some(req.l1).filter(|s| !s.is_empty()),
            target_accent: accent_from_proto(req.target_accent),
            hint: Some(req.hint).filter(|s| !s.trim().is_empty()),
            audio_quality: audio::quality(&samples),
        };
        let started = std::time::Instant::now();
        let fut = pipeline.score_answer(meta, samples);
        let out = match deadline {
            None => fut.await,
            Some(d) => tokio::time::timeout(d.saturating_sub(Duration::from_millis(5)), fut)
                .await
                .unwrap_or(Err(FreeSpeechError::Timeout)),
        };
        match out {
            Ok(r) => {
                tracing::info!(attempt_id = %r.attempt_id, ms = started.elapsed().as_millis() as u64,
                    audio_ms = r.duration_ms, words = r.words.len(), scored = r.scored_word_ratio, "free speech scored");
                Ok(Response::new(result_to_proto(&r)))
            }
            Err(e) => {
                tracing::warn!(error = %e, "free speech failed");
                Err(status_of(&e))
            }
        }
    }

    type StreamFreeSpeechStream = UpdateStream;

    async fn stream_free_speech(
        &self,
        request: Request<Streaming<pb::FreeSpeechStreamRequest>>,
    ) -> Result<Response<Self::StreamFreeSpeechStream>, Status> {
        let pipeline = self.pipeline()?;
        let mut inbound = request.into_inner();
        let first = inbound
            .message()
            .await?
            .ok_or_else(|| Status::invalid_argument("empty stream"))?;
        let Some(pb::free_speech_stream_request::Msg::Config(cfg)) = first.msg else {
            return Err(Status::invalid_argument(
                "the first message must be `config`",
            ));
        };
        let meta = Meta {
            attempt_id: parse_attempt(&cfg.attempt_id)?,
            task: task_from_proto(cfg.task),
            l1: Some(cfg.l1).filter(|s| !s.is_empty()),
            target_accent: accent_from_proto(cfg.target_accent),
            hint: Some(cfg.hint).filter(|s| !s.trim().is_empty()),
            // Not known until the end; per-run checks guard noisy stretches.
            audio_quality: clearspeak_domain::AudioQuality {
                snr_db: 0.0,
                clipped: false,
                too_short: false,
            },
        };
        let (tx, rx) = mpsc::channel::<Result<pb::FreeSpeechUpdate, Status>>(16);
        let (atx, mut arx) = mpsc::unbounded_channel::<Inbound>();
        // Reader: decode frames as they arrive so the client is never blocked
        // by scoring.
        tokio::spawn(async move {
            loop {
                let msg = match inbound.message().await {
                    Ok(Some(m)) => m,
                    Ok(None) => {
                        let _ = atx.send(Inbound::End);
                        return;
                    }
                    Err(s) => {
                        let _ = atx.send(Inbound::Abort(s));
                        return;
                    }
                };
                let item = match msg.msg {
                    Some(pb::free_speech_stream_request::Msg::Pcm16Mono16k(b)) => {
                        if b.len() > MAX_STREAM_CHUNK_BYTES {
                            Inbound::Abort(Status::invalid_argument(format!(
                                "audio chunk of {} bytes is over {MAX_STREAM_CHUNK_BYTES}",
                                b.len()
                            )))
                        } else {
                            match audio::decode_pcm16_le(&b) {
                                Ok(s) => Inbound::Audio(s),
                                Err(e) => Inbound::Abort(Status::invalid_argument(e.to_string())),
                            }
                        }
                    }
                    Some(pb::free_speech_stream_request::Msg::EndOfSpeech(_)) => Inbound::End,
                    Some(pb::free_speech_stream_request::Msg::Config(_)) => {
                        Inbound::Abort(Status::invalid_argument("`config` sent twice"))
                    }
                    None => continue,
                };
                let stop = !matches!(item, Inbound::Audio(_));
                if atx.send(item).is_err() || stop {
                    return;
                }
            }
        });
        // Worker: own the session, emit partials, then the final result.
        tokio::spawn(async move {
            let mut session = StreamSession::new(pipeline, meta, cfg.max_duration_ms);
            let mut ended = false;
            while !ended {
                let Some(first) = arx.recv().await else {
                    return;
                };
                let mut items = vec![first];
                while let Ok(more) = arx.try_recv() {
                    items.push(more);
                }
                for item in items {
                    match item {
                        Inbound::Audio(s) => {
                            if !session.push(&s) {
                                // audio_too_long: stop reading and finalise.
                                ended = true;
                            }
                        }
                        Inbound::End => ended = true,
                        Inbound::Abort(s) => {
                            let _ = tx.send(Err(s)).await;
                            return;
                        }
                    }
                    if ended {
                        break;
                    }
                }
                if ended {
                    break;
                }
                match session.process_ready().await {
                    Ok(Some(p)) => {
                        let update = pb::FreeSpeechUpdate {
                            update: Some(pb::free_speech_update::Update::Partial(result_to_proto(
                                &p,
                            ))),
                            processed_ms: session.received_ms(),
                        };
                        if tx.send(Ok(update)).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        let _ = tx.send(Err(status_of(&e))).await;
                        return;
                    }
                }
            }
            let received = session.received_ms();
            match session.finish().await {
                Ok(r) => {
                    tracing::info!(attempt_id = %r.attempt_id, audio_ms = r.duration_ms, words = r.words.len(), "free speech stream scored");
                    let _ = tx
                        .send(Ok(pb::FreeSpeechUpdate {
                            update: Some(pb::free_speech_update::Update::FinalResult(
                                result_to_proto(&r),
                            )),
                            processed_ms: received,
                        }))
                        .await;
                }
                Err(e) => {
                    let _ = tx.send(Err(status_of(&e))).await;
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(rx))))
    }
}

/// Interceptor enforcing an optional shared secret (`SCORING_SHARED_SECRET`),
/// the same rule as the read-speech service.
#[derive(Clone)]
pub struct SharedSecret {
    expected: Option<Arc<str>>,
}

impl std::fmt::Debug for SharedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedSecret")
            .field("enabled", &self.expected.is_some())
            .finish()
    }
}

impl SharedSecret {
    /// `None` (or empty) disables the check.
    pub fn new(secret: Option<String>) -> Self {
        Self {
            expected: secret.filter(|s| !s.is_empty()).map(Arc::from),
        }
    }
}

fn secret_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

impl Interceptor for SharedSecret {
    fn call(&mut self, req: Request<()>) -> Result<Request<()>, Status> {
        let Some(expected) = &self.expected else {
            return Ok(req);
        };
        let ok = req
            .metadata()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| secret_eq(t.as_bytes(), expected.as_bytes()));
        if ok {
            Ok(req)
        } else {
            Err(Status::unauthenticated("missing or invalid credentials"))
        }
    }
}

/// The intelligibility scorer for final results: `INTELLIGIBILITY_MODEL_PATH`, else the
/// shipped model. A bad path logs and falls back to the shipped model, never to no score.
pub fn intelligibility_from_env() -> Option<Arc<dyn crate::backend::IntelligibilityHook>> {
    let model = clearspeak_intelligibility::IntelligibilityModel::from_env().unwrap_or_else(|e| {
        tracing::warn!(error = %e, "INTELLIGIBILITY_MODEL_PATH unusable: using the shipped model");
        clearspeak_intelligibility::IntelligibilityModel::shipped()
    });
    tracing::info!(version = %model.version, "intelligibility model");
    Some(Arc::new(model))
}

#[cfg(test)]
mod intelligibility_env_tests {
    #[test]
    fn default_env_yields_a_hook() {
        // Unset in the test environment: the shipped model is used.
        if std::env::var("INTELLIGIBILITY_MODEL_PATH").is_err() {
            assert!(super::intelligibility_from_env().is_some());
        }
    }
}
