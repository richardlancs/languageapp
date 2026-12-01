//! The tonic implementation of `clearspeak.scoring.v1.Scoring`.
//!
//! Status codes:
//! * `INVALID_ARGUMENT`: bad `attempt_id`, no audio, undecodable audio, empty
//!   target text, a word that is neither in the lexicon nor in `expected`,
//!   invalid expected phones, an `expected` word that matches no text word.
//! * `NOT_FOUND`: `audio_key` does not exist.
//! * `FAILED_PRECONDITION`: `audio_key` given but no [`AudioSource`] configured.
//! * `UNAVAILABLE`: the audio store failed.
//! * `DEADLINE_EXCEEDED`: the request deadline (`grpc-timeout`) passed. The
//!   service answers [`DEADLINE_MARGIN`] before the deadline so the client sees
//!   this code rather than tonic's own `CANCELLED`. Work already handed to the
//!   blocking pool finishes in the background and is discarded.
//! * `RESOURCE_EXHAUSTED`: more than `SCORING_MAX_QUEUE` (default 8) requests are already
//!   queued or running; the gateway reports `scoring_unavailable`.
//! * `INTERNAL`: the model failed.
//!
//! Strictness: `ScoreRequest.strictness` when set, else `SCORING_STRICTNESS`
//! (`intelligible`, `clear` or `near_native`; default `clear`). The result
//! echoes the strictness used.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use clearspeak_domain as domain;
use clearspeak_proto::scoring::v1 as pb;
use clearspeak_speech::audio;
use tonic::service::Interceptor;
use tonic::service::interceptor::InterceptedService;
use tonic::{Request, Response, Status};

use crate::audio_source::{AudioSource, AudioSourceError};
use crate::scorer::{ExpectedPhones, ScoreError, ScoreInput, Scorer};

/// How long before the client's deadline the service gives up.
pub const DEADLINE_MARGIN: Duration = Duration::from_millis(5);

/// Largest request the server decodes (a 30 s clip is under 1 MiB of PCM16).
pub const MAX_REQUEST_BYTES: usize = 8 * 1024 * 1024;

/// Interceptor enforcing an optional shared secret (`SCORING_SHARED_SECRET`).
#[derive(Clone)]
pub struct SharedSecretAuth {
    expected: Option<Arc<str>>,
}

impl std::fmt::Debug for SharedSecretAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedSecretAuth")
            .field("enabled", &self.expected.is_some())
            .finish()
    }
}

impl SharedSecretAuth {
    /// `None` (or an empty secret) disables the check.
    pub fn new(secret: Option<String>) -> Self {
        Self {
            expected: secret.filter(|s| !s.is_empty()).map(Arc::from),
        }
    }
}

/// Constant-time equality for secrets.
fn secret_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

impl Interceptor for SharedSecretAuth {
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

/// Default for `SCORING_MAX_QUEUE`.
pub const DEFAULT_MAX_QUEUE: usize = 8;

/// Bounds the scoring requests queued or running; a full gate sheds load.
#[derive(Debug, Clone)]
pub struct QueueGate {
    pending: Arc<AtomicUsize>,
    max: usize,
}

/// A slot in the [`QueueGate`], released on drop.
#[derive(Debug)]
pub struct QueueSlot(Arc<AtomicUsize>);

impl Drop for QueueSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl QueueGate {
    /// At most `max` slots (at least 1).
    pub fn new(max: usize) -> Self {
        Self {
            pending: Arc::new(AtomicUsize::new(0)),
            max: max.max(1),
        }
    }

    /// `SCORING_MAX_QUEUE`, default [`DEFAULT_MAX_QUEUE`].
    pub fn from_env() -> Self {
        Self::new(
            std::env::var("SCORING_MAX_QUEUE")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(DEFAULT_MAX_QUEUE),
        )
    }

    /// A slot, or `None` when `max` requests are already queued or running.
    pub fn try_acquire(&self) -> Option<QueueSlot> {
        let prev = self.pending.fetch_add(1, Ordering::AcqRel);
        if prev >= self.max {
            self.pending.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(QueueSlot(self.pending.clone()))
    }
}

/// True once `deadline` (if any) has passed.
fn expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|d| Instant::now() >= d)
}

/// The gRPC service.
#[derive(Clone)]
pub struct ScoringService {
    gate: QueueGate,
    scorer: Arc<Scorer>,
    audio: Option<Arc<dyn AudioSource>>,
    reference: Option<Arc<dyn AudioSource>>,
    strictness: domain::Strictness,
}

/// `SCORING_STRICTNESS`, default `clear`. An unknown value logs a warning and
/// uses `clear`.
pub fn strictness_from_env() -> domain::Strictness {
    match std::env::var("SCORING_STRICTNESS") {
        Ok(v) if !v.trim().is_empty() => crate::strict::parse_strictness(&v).unwrap_or_else(|| {
            tracing::warn!(value = %v, "SCORING_STRICTNESS is not intelligible, clear or near_native; using clear");
            domain::Strictness::Clear
        }),
        _ => domain::Strictness::Clear,
    }
}

impl std::fmt::Debug for ScoringService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScoringService")
            .field("scorer", &self.scorer)
            .field("audio_source", &self.audio.is_some())
            .field("reference_source", &self.reference.is_some())
            .field("strictness", &self.strictness)
            .finish()
    }
}

impl ScoringService {
    /// Serve `scorer`, fetching `audio_key` requests from `audio` if given.
    pub fn new(scorer: Arc<Scorer>, audio: Option<Arc<dyn AudioSource>>) -> Self {
        Self {
            gate: QueueGate::from_env(),
            scorer,
            audio,
            reference: None,
            strictness: strictness_from_env(),
        }
    }

    /// Replace the default strictness (default: `SCORING_STRICTNESS`).
    pub fn with_strictness(mut self, strictness: domain::Strictness) -> Self {
        self.strictness = strictness;
        self
    }

    /// Replace the queue bound (default: `SCORING_MAX_QUEUE`).
    pub fn with_queue(mut self, gate: QueueGate) -> Self {
        self.gate = gate;
        self
    }

    /// Fetch `reference_audio_key` from `reference` (the reference bucket).
    pub fn with_reference(mut self, reference: Option<Arc<dyn AudioSource>>) -> Self {
        self.reference = reference;
        self
    }

    /// The item's reference samples, if a valid key is given and readable. A key
    /// outside the reference layout is `INVALID_ARGUMENT`; a missing or unreadable
    /// reference only costs the intonation score.
    async fn reference_samples(&self, key: &str) -> Result<Option<Vec<f32>>, Status> {
        if key.is_empty() {
            return Ok(None);
        }
        if !crate::audio_source::is_reference_audio_key(key) {
            return Err(Status::invalid_argument(format!(
                "reference_audio_key {key:?} is not a reference-audio key"
            )));
        }
        let Some(src) = &self.reference else {
            tracing::debug!(
                key,
                "no reference source configured; scoring without reference"
            );
            return Ok(None);
        };
        let bytes = match src.fetch(key).await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(key, error = %e, "reference audio unavailable");
                return Ok(None);
            }
        };
        match audio::decode_wav(&bytes) {
            // Longer than 30 s is not a reference recording of one item.
            Ok(s) if s.len() <= 30 * 16_000 => Ok(Some(s)),
            Ok(_) => {
                tracing::warn!(key, "reference audio too long, ignored");
                Ok(None)
            }
            Err(e) => {
                tracing::warn!(key, error = %e, "reference audio undecodable, ignored");
                Ok(None)
            }
        }
    }

    /// Wrap in the generated tonic server (request size capped at [`MAX_REQUEST_BYTES`]).
    pub fn into_server(self) -> pb::scoring_server::ScoringServer<Self> {
        pb::scoring_server::ScoringServer::new(self).max_decoding_message_size(MAX_REQUEST_BYTES)
    }

    /// Like [`Self::into_server`], but when `secret` is set every call must carry
    /// `authorization: Bearer <secret>` metadata (else `UNAUTHENTICATED`).
    pub fn into_authenticated_server(
        self,
        secret: Option<String>,
    ) -> InterceptedService<pb::scoring_server::ScoringServer<Self>, SharedSecretAuth> {
        InterceptedService::new(self.into_server(), SharedSecretAuth::new(secret))
    }

    async fn run(
        &self,
        req: pb::ScoreRequest,
        deadline: Option<Instant>,
    ) -> Result<pb::ScoringResult, Status> {
        let attempt_id: uuid::Uuid = req.attempt_id.parse().map_err(|_| {
            Status::invalid_argument(format!("attempt_id {:?} is not a UUID", req.attempt_id))
        })?;
        let samples = match req.audio {
            Some(pb::score_request::Audio::Pcm16Mono16k(b)) => {
                audio::decode_pcm16_le(&b).map_err(|e| Status::invalid_argument(e.to_string()))?
            }
            Some(pb::score_request::Audio::AudioKey(key)) => {
                let src = self.audio.as_ref().ok_or_else(|| {
                    Status::failed_precondition("audio_key given but no audio source is configured")
                })?;
                let bytes = src.fetch(&key).await.map_err(|e| match e {
                    AudioSourceError::NotFound(_) => Status::not_found(e.to_string()),
                    AudioSourceError::InvalidKey(_) => Status::invalid_argument(e.to_string()),
                    AudioSourceError::Unavailable(_) => Status::unavailable(e.to_string()),
                })?;
                audio::decode_wav(&bytes).map_err(|e| Status::invalid_argument(e.to_string()))?
            }
            None => return Err(Status::invalid_argument("no audio in request")),
        };
        let reference = self.reference_samples(&req.reference_audio_key).await?;
        let mut sentence_stress = req.sentence_stress;
        sentence_stress.truncate(64);
        let input = ScoreInput {
            attempt_id,
            samples,
            text: req.target_text,
            expected: req
                .expected
                .into_iter()
                .map(|e| ExpectedPhones {
                    text: e.text,
                    phones: e.phones,
                })
                .collect(),
            l1: Some(req.l1).filter(|s| !s.is_empty()),
            reference,
            sentence_stress,
            strictness: Some(
                clearspeak_proto::phase5a::strictness_from_proto(req.strictness)
                    .unwrap_or(self.strictness),
            ),
        };
        // Fail fast on text problems before queueing for the model.
        self.scorer
            .plan(&input.text, &input.expected)
            .map_err(score_status)?;
        let slot = self
            .gate
            .try_acquire()
            .ok_or_else(|| Status::resource_exhausted("scoring queue is full"))?;
        let scorer = self.scorer.clone();
        let (result, detail) = tokio::task::spawn_blocking(move || {
            // Held until the job ends, even if the caller gave up.
            let _slot = slot;
            // The caller's deadline passed while this waited: skip the inference.
            if expired(deadline) {
                return Err(Status::deadline_exceeded(
                    "deadline passed before scoring started",
                ));
            }
            scorer.score_with_detail(&input).map_err(score_status)
        })
        .await
        .map_err(|e| Status::internal(format!("scoring task failed: {e}")))??;
        result
            .validate()
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(to_proto_with_detail(&result, detail.as_ref()))
    }
}

fn score_status(e: ScoreError) -> Status {
    match e {
        ScoreError::InvalidArgument(m) => Status::invalid_argument(m),
        ScoreError::Internal(m) => Status::internal(m),
    }
}

#[tonic::async_trait]
impl pb::scoring_server::Scoring for ScoringService {
    async fn score(
        &self,
        request: Request<pb::ScoreRequest>,
    ) -> Result<Response<pb::ScoringResult>, Status> {
        let deadline = request
            .metadata()
            .get("grpc-timeout")
            .and_then(|v| v.to_str().ok())
            .and_then(parse_grpc_timeout);
        let req = request.into_inner();
        let started = std::time::Instant::now();
        let out = match deadline {
            None => self.run(req, None).await,
            Some(d) => {
                let budget = d.saturating_sub(DEADLINE_MARGIN);
                if budget.is_zero() {
                    return Err(Status::deadline_exceeded("deadline too short to score"));
                }
                match tokio::time::timeout(budget, self.run(req, Some(started + budget))).await {
                    Ok(r) => r,
                    Err(_) => Err(Status::deadline_exceeded(format!(
                        "scoring did not finish within the {} ms deadline",
                        d.as_millis()
                    ))),
                }
            }
        };
        let outcome = match &out {
            Ok(_) => "ok",
            Err(s) if s.code() == tonic::Code::DeadlineExceeded => "timeout",
            Err(s) if s.code() == tonic::Code::InvalidArgument => "invalid",
            // Includes a full queue (RESOURCE_EXHAUSTED).
            Err(_) => "unavailable",
        };
        clearspeak_telemetry::metrics::record_scoring(outcome, started.elapsed());
        match &out {
            Ok(r) => {
                tracing::info!(attempt_id = %r.attempt_id, ms = started.elapsed().as_millis() as u64, overall = r.overall_0_100, "scored")
            }
            Err(s) => tracing::warn!(code = ?s.code(), message = s.message(), "score failed"),
        }
        out.map(Response::new)
    }
}

/// Parse a `grpc-timeout` header value (`"1500m"`, `"2S"`, ...).
pub fn parse_grpc_timeout(v: &str) -> Option<Duration> {
    if v.len() < 2 || v.len() > 9 {
        return None;
    }
    let (digits, unit) = v.split_at(v.len() - 1);
    let n: u64 = digits.parse().ok()?;
    Some(match unit {
        "H" => Duration::from_secs(n * 3600),
        "M" => Duration::from_secs(n * 60),
        "S" => Duration::from_secs(n),
        "m" => Duration::from_millis(n),
        "u" => Duration::from_micros(n),
        "n" => Duration::from_nanos(n),
        _ => return None,
    })
}

/// Convert a domain result to the wire type.
pub fn to_proto(r: &domain::ScoringResult) -> pb::ScoringResult {
    pb::ScoringResult {
        attempt_id: r.attempt_id.to_string(),
        model_version: r.model_version.clone(),
        audio_quality: Some(pb::AudioQuality {
            snr_db: r.audio_quality.snr_db,
            clipped: r.audio_quality.clipped,
            too_short: r.audio_quality.too_short,
        }),
        words: r
            .words
            .iter()
            .map(|w| pb::WordScore {
                text: w.text.clone(),
                start_ms: w.start_ms,
                end_ms: w.end_ms,
                score_0_100: w.score_0_100 as u32,
                stress: w.stress.map(|s| pb::StressScore {
                    expected_syllable: s.expected_syllable as u32,
                    detected_syllable: s.detected_syllable as u32,
                    correct: s.correct,
                    syllable_count: s.syllable_count as u32,
                    confidence: s.confidence,
                }),
                phones: w
                    .phones
                    .iter()
                    .map(|p| pb::PhoneScore {
                        expected: p.expected.as_str().to_owned(),
                        recognized: p.recognized.map(|q| q.as_str().to_owned()),
                        start_ms: p.start_ms,
                        end_ms: p.end_ms,
                        gop: p.gop,
                        score_0_100: p.score_0_100 as u32,
                        error: phone_error(p.error) as i32,
                        confidence: p.confidence,
                        level: clearspeak_proto::phase5a::level_to_proto(p.level),
                        p_accented: p.p_accented,
                        p_wrong: p.p_wrong,
                    })
                    .collect(),
            })
            .collect(),
        prosody: r.prosody.map(|p| pb::ProsodyScore {
            rhythm_npvi: p.rhythm_npvi,
            intonation_0_100: p.intonation_0_100.map(u32::from),
            sentence_stress_0_100: p.sentence_stress_0_100.map(u32::from),
            score_0_100: Some(p.score_0_100 as u32),
            lexical_stress_0_100: p.lexical_stress_0_100.map(u32::from),
            rhythm_0_100: p.rhythm_0_100.map(u32::from),
            reference_npvi: p.reference_npvi,
        }),
        overall_0_100: r.overall_0_100 as u32,
        prosody_detail: None,
        utterance_check: clearspeak_proto::phase5a::check_to_proto(&r.utterance_check),
        strictness: clearspeak_proto::phase5a::strictness_to_proto(r.strictness),
    }
}

/// Convert a domain result and its prosody detail to the wire type.
pub fn to_proto_with_detail(
    r: &domain::ScoringResult,
    detail: Option<&domain::ProsodyDetail>,
) -> pb::ScoringResult {
    let mut out = to_proto(r);
    out.prosody_detail = detail.map(detail_to_proto);
    out
}

/// `ProsodyDetail` on the wire: `None` F0 becomes 0.0, no reference becomes an
/// empty list.
pub fn detail_to_proto(d: &domain::ProsodyDetail) -> pb::ProsodyDetail {
    let hz = |v: &[Option<f32>]| v.iter().map(|f| f.unwrap_or(0.0)).collect();
    pb::ProsodyDetail {
        model_version: d.model_version.clone(),
        frame_ms: d.frame_ms as u32,
        learner_f0_hz: hz(&d.learner_f0_hz),
        reference_f0_hz: d.reference_f0_hz.as_deref().map(hz).unwrap_or_default(),
        syllables: d
            .syllables
            .iter()
            .map(|s| pb::SyllableProsody {
                word_index: s.word_index,
                syllable_index: s.syllable_index as u32,
                start_ms: s.start_ms,
                end_ms: s.end_ms,
                expected_stress: s.expected_stress.digit() as u32,
                prominence: s.prominence,
                detected_primary: s.detected_primary,
            })
            .collect(),
        nuclear_stress: d.nuclear_stress.map(|n| pb::NuclearStress {
            expected_word_index: n.expected_word_index,
            detected_word_index: n.detected_word_index,
            correct: n.correct,
        }),
    }
}

fn phone_error(e: Option<domain::PhoneError>) -> pb::PhoneError {
    match e {
        None => pb::PhoneError::None,
        Some(domain::PhoneError::Substitution) => pb::PhoneError::Substitution,
        Some(domain::PhoneError::Deletion) => pb::PhoneError::Deletion,
        Some(domain::PhoneError::Insertion) => pb::PhoneError::Insertion,
        Some(domain::PhoneError::Distortion) => pb::PhoneError::Distortion,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scorer::tests::{FakeModel, lexicon, speech};
    use clearspeak_mdd::Classifier;
    use pb::scoring_client::ScoringClient;
    use tonic::Code;

    fn pcm(samples: &[f32]) -> Vec<u8> {
        samples
            .iter()
            .flat_map(|v| ((v * 32767.0) as i16).to_le_bytes())
            .collect()
    }

    async fn serve(delay: Duration) -> ScoringClient<tonic::transport::Channel> {
        serve_with(delay, None).await
    }

    async fn serve_with(
        delay: Duration,
        reference: Option<Arc<dyn AudioSource>>,
    ) -> ScoringClient<tonic::transport::Channel> {
        // One "cat" then silence over the 0.5 s request (25 frames): a script that
        // repeats would say "cat cat cat ..." and fail the utterance check.
        let mut script = vec![None, Some("k"), Some("æ"), Some("t")];
        script.resize(25, None);
        let mut fake = FakeModel::new(script);
        fake.delay = delay;
        let scorer = Arc::new(
            Scorer::new(Box::new(fake), lexicon(), Classifier::threshold_baseline()).unwrap(),
        );
        let svc = ScoringService::new(scorer, None).with_reference(reference);
        let incoming =
            tonic::transport::server::TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = incoming.local_addr().unwrap();
        tokio::spawn(
            tonic::transport::Server::builder()
                .add_service(svc.into_server())
                .serve_with_incoming(incoming),
        );
        ScoringClient::connect(format!("http://{addr}"))
            .await
            .unwrap()
    }

    fn req(text: &str) -> pb::ScoreRequest {
        pb::ScoreRequest {
            attempt_id: "6f1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f10".into(),
            audio: Some(pb::score_request::Audio::Pcm16Mono16k(pcm(&speech(0.5)))),
            target_text: text.into(),
            expected: vec![],
            l1: "ko".into(),
            target_accent: pb::Accent::Us as i32,
            reference_audio_key: String::new(),
            sentence_stress: vec![],
            strictness: None,
        }
    }

    /// A 16 kHz mono PCM16 WAV file.
    fn wav(samples: &[f32]) -> Vec<u8> {
        let data = pcm(samples);
        let mut w = Vec::with_capacity(44 + data.len());
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&16_000u32.to_le_bytes());
        w.extend_from_slice(&32_000u32.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        w
    }

    #[tokio::test]
    async fn reference_audio_by_strict_key() {
        let dir = std::env::temp_dir().join(format!(
            "cs-ref-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(dir.join("ref/us/test")).unwrap();
        std::fs::write(dir.join("ref/us/test/cat.wav"), wav(&speech(0.5))).unwrap();
        std::fs::write(dir.join("secret.wav"), wav(&speech(0.5))).unwrap();
        let src: Arc<dyn AudioSource> = Arc::new(crate::audio_source::FsAudioSource::new(&dir));
        let mut c = serve_with(Duration::ZERO, Some(src)).await;

        let mut r = req("cat");
        r.reference_audio_key = "ref/us/test/cat.wav".into();
        r.sentence_stress = vec![0];
        let out = c.score(r).await.unwrap().into_inner();
        let d = out.prosody_detail.unwrap();
        assert_eq!(d.reference_f0_hz.len(), d.learner_f0_hz.len());

        // A missing reference only costs intonation.
        let mut r = req("cat");
        r.reference_audio_key = "ref/us/test/dog.wav".into();
        let out = c.score(r).await.unwrap().into_inner();
        assert!(out.prosody_detail.unwrap().reference_f0_hz.is_empty());

        // Any other layout is refused, so the bucket cannot be read through this field.
        for key in [
            "secret.wav",
            "ref/us/test/../../secret.wav",
            "audio/x/y/normalised.wav",
        ] {
            let mut r = req("cat");
            r.reference_audio_key = key.into();
            assert_eq!(
                c.score(r).await.unwrap_err().code(),
                Code::InvalidArgument,
                "{key}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn grpc_score_ok_and_error_codes() {
        let mut c = serve(Duration::ZERO).await;
        let r = c.score(req("cat")).await.unwrap().into_inner();
        assert_eq!(r.attempt_id, "6f1c1c3e-1d2b-4c1e-9a55-0d5c8b7b2f10");
        assert_eq!(r.words.len(), 1);
        assert_eq!(r.words[0].phones.len(), 3);
        assert_eq!(r.words[0].phones[1].expected, "AE");
        assert_eq!(r.words[0].phones[1].error, pb::PhoneError::None as i32);
        assert_eq!(
            r.words[0].phones[1].level,
            Some(pb::PhoneLevel::Native as i32)
        );
        assert!(r.words[0].phones[1].p_wrong.is_some());
        assert_eq!(
            r.utterance_check.as_ref().map(|u| u.status),
            Some(pb::UtteranceStatus::Matched as i32)
        );
        assert_eq!(r.strictness, Some(pb::Strictness::Clear as i32));
        let mut strict_req = req("cat");
        strict_req.strictness = Some(pb::Strictness::NearNative as i32);
        let r2 = c.score(strict_req).await.unwrap().into_inner();
        assert_eq!(r2.strictness, Some(pb::Strictness::NearNative as i32));
        let d = r
            .prosody_detail
            .as_ref()
            .expect("prosody detail on the wire");
        assert_eq!(d.frame_ms, 20);
        assert_eq!(d.learner_f0_hz.len(), 25);
        assert!(d.reference_f0_hz.is_empty());
        assert_eq!(d.syllables.len(), 1);

        let e = c.score(req("")).await.unwrap_err();
        assert_eq!(e.code(), Code::InvalidArgument);
        let e = c.score(req("cat qwzx")).await.unwrap_err();
        assert_eq!(e.code(), Code::InvalidArgument);
        assert!(e.message().contains("qwzx"), "{}", e.message());

        let mut bad = req("cat");
        bad.attempt_id = "nope".into();
        assert_eq!(
            c.score(bad).await.unwrap_err().code(),
            Code::InvalidArgument
        );
        let mut odd = req("cat");
        odd.audio = Some(pb::score_request::Audio::Pcm16Mono16k(vec![1, 2, 3]));
        assert_eq!(
            c.score(odd).await.unwrap_err().code(),
            Code::InvalidArgument
        );
        let mut key = req("cat");
        key.audio = Some(pb::score_request::Audio::AudioKey("x.wav".into()));
        assert_eq!(
            c.score(key).await.unwrap_err().code(),
            Code::FailedPrecondition
        );

        let mut ov = req("cat qwzx");
        ov.expected = vec![pb::ExpectedWord {
            text: "qwzx".into(),
            phones: vec!["K".into(), "W".into()],
        }];
        let r = c.score(ov).await.unwrap().into_inner();
        // The audio says only "cat": the override is planned, and the check
        // reports a partial read with the covered word only.
        let check = r.utterance_check.expect("utterance check");
        assert_eq!(check.status, pb::UtteranceStatus::Partial as i32);
        assert_eq!(r.overall_0_100, 0);
        assert_eq!(r.words.len(), 1);
        assert_eq!(r.words[0].text, "cat");
        assert_eq!(r.strictness, Some(pb::Strictness::Clear as i32));
    }

    #[tokio::test]
    async fn grpc_deadline_exceeded() {
        let mut c = serve(Duration::from_millis(1000)).await;
        let mut r = Request::new(req("cat"));
        r.set_timeout(Duration::from_millis(100));
        let e = c.score(r).await.unwrap_err();
        // Under CPU load the client-side timer can fire before the server's
        // early DEADLINE_EXCEEDED arrives; tonic then reports Cancelled.
        assert!(
            matches!(e.code(), Code::DeadlineExceeded | Code::Cancelled),
            "{e:?}"
        );
        // A generous deadline succeeds.
        let mut r = Request::new(req("cat"));
        r.set_timeout(Duration::from_secs(5));
        assert!(c.score(r).await.is_ok());
    }

    #[test]
    fn parses_grpc_timeout() {
        assert_eq!(
            parse_grpc_timeout("1500m"),
            Some(Duration::from_millis(1500))
        );
        assert_eq!(parse_grpc_timeout("2S"), Some(Duration::from_secs(2)));
        assert_eq!(parse_grpc_timeout("10u"), Some(Duration::from_micros(10)));
        assert_eq!(parse_grpc_timeout("m"), None);
        assert_eq!(parse_grpc_timeout("12x"), None);
    }

    #[tokio::test]
    async fn shared_secret_is_enforced() {
        let scorer = Arc::new(
            Scorer::new(
                Box::new(FakeModel::new({
                    let mut script = vec![None, Some("k"), Some("æ"), Some("t")];
                    script.resize(25, None);
                    script
                })),
                lexicon(),
                Classifier::threshold_baseline(),
            )
            .unwrap(),
        );
        let svc =
            ScoringService::new(scorer, None).into_authenticated_server(Some("s3cret".into()));
        let incoming =
            tonic::transport::server::TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = incoming.local_addr().unwrap();
        tokio::spawn(
            tonic::transport::Server::builder()
                .add_service(svc)
                .serve_with_incoming(incoming),
        );
        let mut c = ScoringClient::connect(format!("http://{addr}"))
            .await
            .unwrap();
        let e = c.score(req("cat")).await.unwrap_err();
        assert_eq!(e.code(), Code::Unauthenticated);
        let mut bad = tonic::Request::new(req("cat"));
        bad.metadata_mut()
            .insert("authorization", "Bearer nope".parse().unwrap());
        assert_eq!(
            c.score(bad).await.unwrap_err().code(),
            Code::Unauthenticated
        );
        let mut good = tonic::Request::new(req("cat"));
        good.metadata_mut()
            .insert("authorization", "Bearer s3cret".parse().unwrap());
        assert_eq!(c.score(good).await.unwrap().into_inner().words.len(), 1);
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;

    #[test]
    fn gate_sheds_load_and_releases_slots() {
        let g = QueueGate::new(2);
        let a = g.try_acquire().expect("first");
        let _b = g.try_acquire().expect("second");
        assert!(g.try_acquire().is_none(), "third must be refused");
        drop(a);
        assert!(g.try_acquire().is_some(), "a freed slot is reusable");
    }

    #[test]
    fn expired_deadlines() {
        assert!(!expired(None));
        assert!(expired(Some(Instant::now() - Duration::from_millis(1))));
        assert!(!expired(Some(Instant::now() + Duration::from_secs(5))));
    }
}
