//! Adapters from external crates and services to the `clearspeak-core` ports.
//!
//! - [`GrpcScorer`]: the scoring service over gRPC (`clearspeak_proto::scoring::v1`),
//!   with a per-call deadline, mapped to `scoring_timeout` / `scoring_unavailable`.
//! - [`WavNormaliser`]: TODO(P1-BE-2) replace with an adapter over
//!   `clearspeak_audio::normalise` (WebM/Opus, Ogg/Opus, WAV; VAD; SNR). Until
//!   then this accepts PCM16 WAV only, downmixes and resamples to 16 kHz.
//! - Blob store: TODO(P1-BE-2) adapter over `clearspeak_blobstore::BlobStore`
//!   (S3 / SeaweedFS); until then `clearspeak_core::fakes::MemoryBlobStore`.
//! - Feedback: TODO(P1-ENG-1) adapter over `clearspeak_engine::FeedbackComposer`;
//!   until then `clearspeak_core::fakes::RuleFeedback`.

use std::str::FromStr;
use std::time::Duration;

use clearspeak_core::ErrorCode;
use clearspeak_core::ports::{
    AudioNormaliser, AudioRejection, NormalisedAudio, ScoreInput, Scorer, ScoringFailure,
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
}

impl GrpcScorer {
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

/// Expected phones for single-word items (the item transcription is split on
/// spaces into phones, so word boundaries are only known for one word).
fn expected_words(input: &ScoreInput) -> Vec<pb::ExpectedWord> {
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
        let mut client = self.client.clone();
        let res = client.score(req).await.map_err(|s| map_status(&s))?;
        from_proto(res.into_inner())
    }
}

/// Stand-in for `clearspeak_audio::normalise` (see module docs).
#[derive(Debug, Clone, Copy)]
pub struct WavNormaliser {
    /// Shortest accepted speech.
    pub min_ms: u32,
    /// Longest accepted recording.
    pub max_ms: u32,
}

impl Default for WavNormaliser {
    fn default() -> Self {
        WavNormaliser {
            min_ms: 300,
            max_ms: 30_000,
        }
    }
}

fn reject(code: ErrorCode) -> AudioRejection {
    AudioRejection {
        code,
        detail: code.learner_detail().to_owned(),
    }
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(at)?,
        *b.get(at + 1)?,
        *b.get(at + 2)?,
        *b.get(at + 3)?,
    ]))
}

/// Parse a PCM16 WAV into mono f32 samples and its sample rate.
fn parse_wav(b: &[u8]) -> Option<(Vec<f32>, u32)> {
    if b.get(0..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut pos, mut fmt, mut data) = (12usize, None, None);
    while pos + 8 <= b.len() {
        let id = b.get(pos..pos + 4)?;
        let len = le32(b, pos + 4)? as usize;
        let body = pos + 8;
        let end = body.checked_add(len)?.min(b.len());
        match id {
            b"fmt " => {
                fmt = Some((
                    le16(b, body)?,
                    le16(b, body + 2)?,
                    le32(b, body + 4)?,
                    le16(b, body + 14)?,
                ))
            }
            b"data" => data = Some(b.get(body..end)?),
            _ => {}
        }
        pos = body.checked_add(len + (len & 1))?;
    }
    let (format, channels, rate, bits) = fmt?;
    let data = data?;
    if format != 1 || bits != 16 || channels == 0 || rate == 0 {
        return None;
    }
    let ch = usize::from(channels);
    let samples = data
        .chunks_exact(2 * ch)
        .map(|frame| {
            let sum: f32 = frame
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0)
                .sum();
            sum / ch as f32
        })
        .collect();
    Some((samples, rate))
}

fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let n = ((x.len() as u64 * u64::from(to)) / u64::from(from)) as usize;
    let step = f64::from(from) / f64::from(to);
    (0..n)
        .map(|i| {
            let t = i as f64 * step;
            let j = t as usize;
            let f = (t - j as f64) as f32;
            let a = x[j.min(x.len() - 1)];
            let b = x[(j + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

fn to_pcm16(x: &[f32]) -> Vec<u8> {
    x.iter()
        .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
        .collect()
}

fn wav_file(pcm: &[u8]) -> Vec<u8> {
    let mut w = Vec::with_capacity(44 + pcm.len());
    let len = u32::try_from(pcm.len()).unwrap_or(u32::MAX);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&16_000u32.to_le_bytes());
    w.extend_from_slice(&32_000u32.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&len.to_le_bytes());
    w.extend_from_slice(pcm);
    w
}

impl AudioNormaliser for WavNormaliser {
    fn normalise(
        &self,
        bytes: &[u8],
        content_type: &str,
    ) -> Result<NormalisedAudio, AudioRejection> {
        if content_type != "audio/wav" {
            return Err(AudioRejection {
                code: ErrorCode::AudioUndecodable,
                detail: "Only WAV is accepted until the audio decoder is integrated.".to_owned(),
            });
        }
        let (samples, rate) =
            parse_wav(bytes).ok_or_else(|| reject(ErrorCode::AudioUndecodable))?;
        let mono = resample(&samples, rate, 16_000);
        let duration_ms = u32::try_from(mono.len() as u64 * 1000 / 16_000).unwrap_or(u32::MAX);
        if duration_ms > self.max_ms {
            return Err(reject(ErrorCode::AudioTooLong));
        }
        if duration_ms < self.min_ms {
            return Err(reject(ErrorCode::AudioTooShort));
        }
        let peak = mono.iter().fold(0f32, |m, s| m.max(s.abs()));
        if peak < 0.003 {
            return Err(reject(ErrorCode::AudioSilent));
        }
        let clipped = mono.iter().filter(|s| s.abs() >= 0.999).count();
        if clipped * 100 > mono.len() {
            return Err(reject(ErrorCode::AudioClipped));
        }
        let pcm16 = to_pcm16(&mono);
        Ok(NormalisedAudio {
            duration_ms,
            wav: wav_file(&pcm16),
            pcm16,
        })
    }
}

/// A PCM16 WAV of a 440 Hz tone (tests and the dev smoke test).
pub fn tone_wav(ms: u32, rate: u32) -> Vec<u8> {
    let n = (u64::from(ms) * u64::from(rate) / 1000) as usize;
    let samples: Vec<f32> = (0..n)
        .map(|i| 0.3 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin())
        .collect();
    let pcm = to_pcm16(&samples);
    let mut w = wav_file(&pcm);
    w[24..28].copy_from_slice(&rate.to_le_bytes());
    w[28..32].copy_from_slice(&(rate * 2).to_le_bytes());
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_round_trip_and_rejections() {
        let n = WavNormaliser::default();
        let a = n.normalise(&tone_wav(1000, 48_000), "audio/wav").unwrap();
        assert!((990..=1000).contains(&a.duration_ms), "{}", a.duration_ms);
        assert_eq!(a.pcm16.len() % 2, 0);
        assert_eq!(&a.wav[0..4], b"RIFF");
        assert_eq!(
            n.normalise(&tone_wav(100, 16_000), "audio/wav")
                .unwrap_err()
                .code,
            ErrorCode::AudioTooShort
        );
        assert_eq!(
            n.normalise(b"garbage", "audio/wav").unwrap_err().code,
            ErrorCode::AudioUndecodable
        );
        assert_eq!(
            n.normalise(b"x", "audio/webm").unwrap_err().code,
            ErrorCode::AudioUndecodable
        );
        let silent = wav_file(&vec![0u8; 32_000]);
        assert_eq!(
            n.normalise(&silent, "audio/wav").unwrap_err().code,
            ErrorCode::AudioSilent
        );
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
