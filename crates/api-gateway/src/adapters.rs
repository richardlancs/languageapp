//! Adapters from external crates and services to the `clearspeak-core` ports.
//!
//! - [`GrpcScorer`] calls the scoring service over gRPC (`clearspeak_proto::scoring::v1`),
//!   with a per-call deadline, mapped to `scoring_timeout` / `scoring_unavailable`.
//! - [`AudioAdapter`] wraps `clearspeak_audio::normalise` (WebM/Opus, Ogg/Opus, WAV, MP4/AAC).
//! - [`BlobAdapter`] wraps any `clearspeak_blobstore::BlobStore` (S3 / SeaweedFS, or in memory).
//! - [`EngineFeedback`] wraps `clearspeak_engine::FeedbackComposer`.
//!
//! Audio goes to scoring inline (`pcm16_mono_16k`), not as `audio_key`: the
//! gateway already holds the normalised samples, so this saves the scoring
//! service an S3 round trip. The normalised WAV is still stored in
//! `S3_BUCKET_AUDIO` (retention rules apply).

use std::str::FromStr;
use std::time::Duration;

use clearspeak_core::ErrorCode;
use clearspeak_core::ports::{
    AudioNormaliser, AudioRejection, BlobError, BlobStore, FeedbackComposer, NormalisedAudio,
    PresignedPut, ScoreInput, Scorer, ScoringFailure,
};
use clearspeak_domain::{
    AudioQuality, PhoneError, PhoneScore, Phoneme, ProsodyScore, ScoringResult, StressScore,
    WordScore,
};
use clearspeak_proto::scoring::v1 as pb;
use tonic::transport::{Channel, Endpoint};

/// gRPC client for the scoring service.
#[derive(Debug, Clone)]
pub struct GrpcScorer {
    client: pb::scoring_client::ScoringClient<Channel>,
    deadline: Duration,
    /// `Bearer <SCORING_SHARED_SECRET>` (marked sensitive so it never shows in Debug output).
    auth: Option<tonic::metadata::MetadataValue<tonic::metadata::Ascii>>,
}

impl GrpcScorer {
    /// Send `authorization: Bearer <secret>` with every call (when the secret is non-empty).
    pub fn with_secret(mut self, secret: Option<&str>) -> anyhow::Result<Self> {
        self.auth = match secret.filter(|s| !s.is_empty()) {
            Some(s) => {
                let mut v: tonic::metadata::MetadataValue<_> =
                    format!("Bearer {s}").parse().map_err(|_| {
                        anyhow::anyhow!("SCORING_SHARED_SECRET must be printable ASCII")
                    })?;
                v.set_sensitive(true);
                Some(v)
            }
            None => None,
        };
        Ok(self)
    }

    /// Lazily connecting client for `addr` (`host:port` or a URL).
    pub fn new(addr: &str, deadline: Duration) -> anyhow::Result<Self> {
        let url = if addr.contains("://") {
            addr.to_owned()
        } else {
            format!("http://{addr}")
        };
        let channel = Endpoint::from_shared(url)?
            .connect_timeout(Duration::from_millis(500))
            .timeout(deadline)
            .tcp_nodelay(true)
            .connect_lazy();
        Ok(GrpcScorer {
            client: pb::scoring_client::ScoringClient::new(channel),
            deadline,
            auth: None,
        })
    }
}

/// Map a gRPC status to a scoring failure.
pub fn map_status(s: &tonic::Status) -> ScoringFailure {
    match s.code() {
        tonic::Code::DeadlineExceeded | tonic::Code::Cancelled => ScoringFailure::Timeout,
        tonic::Code::InvalidArgument => ScoringFailure::InvalidResponse(s.message().to_owned()),
        _ => ScoringFailure::Unavailable(format!("{:?}: {}", s.code(), s.message())),
    }
}

/// Expected phones: the item's per-word phones from the content bank; failing
/// that, the item transcription for single-word items.
fn expected_words(input: &ScoreInput) -> Vec<pb::ExpectedWord> {
    if !input.expected.is_empty() {
        return input
            .expected
            .iter()
            .map(|(text, phones)| pb::ExpectedWord {
                text: text.clone(),
                phones: phones.clone(),
            })
            .collect();
    }
    let single_word =
        input.item_kind == "word" && !input.target_text.trim().contains(char::is_whitespace);
    if single_word && !input.item_phones.trim().is_empty() && !input.item_phones.contains('/') {
        vec![pb::ExpectedWord {
            text: input.target_text.trim().to_owned(),
            phones: input
                .item_phones
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        }]
    } else {
        Vec::new()
    }
}

fn u8_score(field: &str, v: u32) -> Result<u8, ScoringFailure> {
    u8::try_from(v)
        .ok()
        .filter(|s| *s <= 100)
        .ok_or_else(|| ScoringFailure::InvalidResponse(format!("{field} = {v}")))
}

/// Convert the wire result to the domain type. Insertions (no expected phone)
/// cannot be represented in `PhoneScore` yet and are dropped.
pub fn from_proto(r: pb::ScoringResult) -> Result<ScoringResult, ScoringFailure> {
    let bad = |m: String| ScoringFailure::InvalidResponse(m);
    let attempt_id = uuid::Uuid::parse_str(&r.attempt_id).map_err(|e| bad(e.to_string()))?;
    let q = r.audio_quality.unwrap_or_default();
    let mut words = Vec::with_capacity(r.words.len());
    for w in r.words {
        let mut phones = Vec::with_capacity(w.phones.len());
        for p in w.phones {
            if p.expected.is_empty() {
                continue;
            }
            let expected = Phoneme::from_str(&p.expected).map_err(|e| bad(e.to_string()))?;
            let recognized = match p.recognized.as_deref() {
                None | Some("") => None,
                Some(s) => Some(Phoneme::from_str(s).map_err(|e| bad(e.to_string()))?),
            };
            let error = match pb::PhoneError::try_from(p.error).map_err(|e| bad(e.to_string()))? {
                pb::PhoneError::None => None,
                pb::PhoneError::Substitution => Some(PhoneError::Substitution),
                pb::PhoneError::Deletion => Some(PhoneError::Deletion),
                pb::PhoneError::Insertion => Some(PhoneError::Insertion),
                pb::PhoneError::Distortion => Some(PhoneError::Distortion),
            };
            phones.push(PhoneScore {
                expected,
                recognized,
                start_ms: p.start_ms,
                end_ms: p.end_ms,
                gop: p.gop,
                score_0_100: u8_score("phone.score_0_100", p.score_0_100)?,
                error,
                confidence: p.confidence,
            });
        }
        let stress = match w.stress {
            None => None,
            Some(s) => Some(StressScore {
                expected_syllable: u8::try_from(s.expected_syllable)
                    .map_err(|e| bad(e.to_string()))?,
                detected_syllable: u8::try_from(s.detected_syllable)
                    .map_err(|e| bad(e.to_string()))?,
                correct: s.correct,
                // proto 1.0 has neither; P2-ML-1 adds them (proto fields 4 and 5).
                syllable_count: 0,
                confidence: 0.0,
            }),
        };
        words.push(WordScore {
            text: w.text,
            start_ms: w.start_ms,
            end_ms: w.end_ms,
            score_0_100: u8_score("word.score_0_100", w.score_0_100)?,
            stress,
            phones,
        });
    }
    let prosody = match r.prosody {
        None => None,
        Some(p) => Some(ProsodyScore {
            score_0_100: u8_score("prosody.sentence_stress_0_100", p.sentence_stress_0_100)?,
            rhythm_npvi: Some(p.rhythm_npvi),
            intonation_0_100: Some(u8_score("prosody.intonation_0_100", p.intonation_0_100)?),
            lexical_stress_0_100: None,
            sentence_stress_0_100: None,
            rhythm_0_100: None,
            reference_npvi: None,
        }),
    };
    Ok(ScoringResult {
        attempt_id,
        model_version: r.model_version,
        audio_quality: AudioQuality {
            snr_db: q.snr_db,
            clipped: q.clipped,
            too_short: q.too_short,
        },
        words,
        prosody,
        overall_0_100: u8_score("overall_0_100", r.overall_0_100)?,
    })
}

#[async_trait::async_trait]
impl Scorer for GrpcScorer {
    async fn score(&self, input: ScoreInput) -> Result<ScoringResult, ScoringFailure> {
        let accent = if input.target_accent == "uk" {
            pb::Accent::Uk
        } else {
            pb::Accent::Us
        };
        let expected = expected_words(&input);
        let mut req = tonic::Request::new(pb::ScoreRequest {
            attempt_id: input.attempt_id.to_string(),
            target_text: input.target_text,
            expected,
            l1: input.l1.unwrap_or_default(),
            target_accent: accent as i32,
            audio: Some(pb::score_request::Audio::Pcm16Mono16k(input.pcm16)),
        });
        req.set_timeout(self.deadline);
        if let Some(a) = &self.auth {
            req.metadata_mut().insert("authorization", a.clone());
        }
        let mut client = self.client.clone();
        let res = client.score(req).await.map_err(|s| map_status(&s))?;
        from_proto(res.into_inner())
    }
}

/// `clearspeak_audio::normalise` behind the core port. `AudioError::code()` is
/// the OpenAPI `ErrorCode`; its HTTP status (413 / 415 / 422) follows from it.
#[derive(Debug, Clone, Default)]
pub struct AudioAdapter {
    /// Limits (defaults match the spec: 30 s, 2 MiB, 0.3 s of speech).
    pub limits: clearspeak_audio::Limits,
}

impl AudioNormaliser for AudioAdapter {
    fn normalise(
        &self,
        bytes: &[u8],
        content_type: &str,
    ) -> Result<NormalisedAudio, AudioRejection> {
        match clearspeak_audio::normalise(bytes, content_type, &self.limits) {
            Ok(a) => Ok(NormalisedAudio {
                duration_ms: a.duration_ms,
                wav: a.to_wav_bytes(),
                pcm16: a.to_pcm16(),
            }),
            Err(e) => {
                let code = ErrorCode::parse(e.code()).unwrap_or(ErrorCode::AudioUndecodable);
                debug_assert_eq!(code.http_status(), e.http_status());
                tracing::info!(code = e.code(), error = %e, "audio rejected");
                Err(AudioRejection {
                    code,
                    detail: code.learner_detail().to_owned(),
                })
            }
        }
    }
}

/// A `clearspeak_blobstore::BlobStore` (S3 or in-memory) behind the core port.
pub struct BlobAdapter<B>(pub B);

fn blob_err(e: clearspeak_blobstore::BlobError) -> BlobError {
    BlobError(e.to_string())
}

#[async_trait::async_trait]
impl<B: clearspeak_blobstore::BlobStore + 'static> BlobStore for BlobAdapter<B> {
    async fn put(
        &self,
        key: &str,
        bytes: bytes::Bytes,
        content_type: &str,
    ) -> Result<(), BlobError> {
        self.0.put(key, bytes, content_type).await.map_err(blob_err)
    }

    async fn get(&self, key: &str) -> Result<Option<bytes::Bytes>, BlobError> {
        match self.0.get(key).await {
            Ok(b) => Ok(Some(b)),
            Err(clearspeak_blobstore::BlobError::NotFound(_)) => Ok(None),
            Err(e) => Err(blob_err(e)),
        }
    }

    async fn head(&self, key: &str) -> Result<Option<u64>, BlobError> {
        self.0.head(key).await.map_err(blob_err)
    }

    /// S3 presigned PUTs cannot cap the size; core re-checks it at upload-complete.
    async fn presign_put(
        &self,
        key: &str,
        content_type: &str,
        _max_bytes: u64,
        ttl: Duration,
    ) -> Result<PresignedPut, BlobError> {
        let p = self
            .0
            .presign_put(key, content_type, ttl)
            .await
            .map_err(blob_err)?;
        Ok(PresignedPut {
            url: p.url,
            headers: p.headers,
            expires_at: p.expires_at,
        })
    }

    async fn presign_get(&self, key: &str, ttl: Duration) -> Result<String, BlobError> {
        self.0.presign_get(key, ttl).await.map_err(blob_err)
    }

    async fn delete(&self, key: &str) -> Result<(), BlobError> {
        self.0.delete(key).await.map_err(blob_err)
    }
}

/// `clearspeak_engine::FeedbackComposer` behind the core port.
pub struct EngineFeedback(pub clearspeak_engine::FeedbackComposer);

impl FeedbackComposer for EngineFeedback {
    fn compose(
        &self,
        result: &ScoringResult,
        l1: Option<&str>,
        ui_lang: &str,
    ) -> Vec<clearspeak_domain::FeedbackTip> {
        self.0.compose(result, l1, ui_lang)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        for v in [1u16, 1] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        for v in [rate, rate * 2] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        for v in [2u16, 16] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        w
    }

    #[test]
    fn audio_adapter_maps_real_decoder_results() {
        let rate = 48_000u32;
        let mut s = vec![0i16; (rate / 2) as usize];
        s.extend((0..rate).map(|i| {
            (8000.0 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / rate as f32).sin()) as i16
        }));
        s.extend(vec![0i16; (rate / 2) as usize]);
        let a = AudioAdapter::default();
        let ok = a.normalise(&wav(&s, rate), "audio/wav").unwrap();
        assert!(ok.duration_ms >= 900, "{}", ok.duration_ms);
        assert_eq!(ok.pcm16.len() + 44, ok.wav.len());
        assert_eq!(
            a.normalise(b"not audio at all", "audio/webm")
                .unwrap_err()
                .code,
            ErrorCode::AudioUndecodable
        );
        let e = a.normalise(b"x", "audio/mpeg").unwrap_err();
        assert_eq!(
            (e.code, e.code.http_status()),
            (ErrorCode::UnsupportedMediaType, 415)
        );
        let silent = a
            .normalise(&wav(&vec![0i16; rate as usize], rate), "audio/wav")
            .unwrap_err();
        assert_eq!(silent.code.http_status(), 422);
    }

    #[test]
    fn proto_conversion_rejects_bad_scores_and_drops_insertions() {
        let id = uuid::Uuid::new_v4();
        let mut r = pb::ScoringResult {
            attempt_id: id.to_string(),
            model_version: "m".into(),
            audio_quality: None,
            words: vec![pb::WordScore {
                text: "think".into(),
                start_ms: 0,
                end_ms: 10,
                score_0_100: 50,
                stress: None,
                phones: vec![
                    pb::PhoneScore {
                        expected: "TH".into(),
                        recognized: Some("S".into()),
                        score_0_100: 20,
                        error: 1,
                        confidence: 0.9,
                        ..Default::default()
                    },
                    pb::PhoneScore {
                        expected: String::new(),
                        recognized: Some("AH".into()),
                        error: 3,
                        ..Default::default()
                    },
                    pb::PhoneScore {
                        expected: "K".into(),
                        recognized: None,
                        error: 2,
                        ..Default::default()
                    },
                ],
            }],
            prosody: None,
            overall_0_100: 50,
        };
        let d = from_proto(r.clone()).unwrap();
        assert_eq!(d.attempt_id, id);
        assert_eq!(d.words[0].phones.len(), 2);
        assert_eq!(d.words[0].phones[1].recognized, None);
        assert_eq!(d.words[0].phones[1].error, Some(PhoneError::Deletion));
        r.overall_0_100 = 101;
        assert!(matches!(
            from_proto(r),
            Err(ScoringFailure::InvalidResponse(_))
        ));
    }

    #[test]
    fn status_mapping() {
        assert_eq!(
            map_status(&tonic::Status::deadline_exceeded("x")),
            ScoringFailure::Timeout
        );
        assert!(matches!(
            map_status(&tonic::Status::unavailable("x")),
            ScoringFailure::Unavailable(_)
        ));
    }
}
