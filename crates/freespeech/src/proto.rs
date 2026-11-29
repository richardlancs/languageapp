//! Domain <-> wire conversions for `clearspeak.freespeech.v1`.

use clearspeak_domain as d;
use clearspeak_proto::freespeech::v1 as pb;
use clearspeak_proto::scoring::v1 as spb;

/// Domain task from the wire (`UNSPECIFIED` is an open question).
pub fn task_from_proto(t: i32) -> d::FreeSpeechTask {
    match pb::FreeSpeechTask::try_from(t).unwrap_or(pb::FreeSpeechTask::Unspecified) {
        pb::FreeSpeechTask::PictureDescription => d::FreeSpeechTask::PictureDescription,
        pb::FreeSpeechTask::InterviewAnswer => d::FreeSpeechTask::InterviewAnswer,
        pb::FreeSpeechTask::ConversationTurn => d::FreeSpeechTask::ConversationTurn,
        pb::FreeSpeechTask::OpenQuestion | pb::FreeSpeechTask::Unspecified => {
            d::FreeSpeechTask::OpenQuestion
        }
    }
}

/// Wire task.
pub fn task_to_proto(t: d::FreeSpeechTask) -> pb::FreeSpeechTask {
    match t {
        d::FreeSpeechTask::PictureDescription => pb::FreeSpeechTask::PictureDescription,
        d::FreeSpeechTask::OpenQuestion => pb::FreeSpeechTask::OpenQuestion,
        d::FreeSpeechTask::InterviewAnswer => pb::FreeSpeechTask::InterviewAnswer,
        d::FreeSpeechTask::ConversationTurn => pb::FreeSpeechTask::ConversationTurn,
    }
}

/// Domain accent from the wire (`UNSPECIFIED` is US).
pub fn accent_from_proto(a: i32) -> d::Accent {
    match spb::Accent::try_from(a).unwrap_or(spb::Accent::Unspecified) {
        spb::Accent::Uk => d::Accent::Uk,
        _ => d::Accent::Us,
    }
}

fn reason_to_proto(r: d::LowConfidenceReason) -> pb::LowConfidenceReason {
    match r {
        d::LowConfidenceReason::AsrConfidence => pb::LowConfidenceReason::AsrConfidence,
        d::LowConfidenceReason::AlignmentFailed => pb::LowConfidenceReason::AlignmentFailed,
        d::LowConfidenceReason::AudioQuality => pb::LowConfidenceReason::AudioQuality,
        d::LowConfidenceReason::OutOfVocabulary => pb::LowConfidenceReason::OutOfVocabulary,
        d::LowConfidenceReason::NoSpeech => pb::LowConfidenceReason::NoSpeech,
    }
}

fn reason_from_proto(r: i32) -> d::LowConfidenceReason {
    match pb::LowConfidenceReason::try_from(r).unwrap_or(pb::LowConfidenceReason::Unspecified) {
        pb::LowConfidenceReason::AlignmentFailed => d::LowConfidenceReason::AlignmentFailed,
        pb::LowConfidenceReason::AudioQuality => d::LowConfidenceReason::AudioQuality,
        pb::LowConfidenceReason::OutOfVocabulary => d::LowConfidenceReason::OutOfVocabulary,
        pb::LowConfidenceReason::NoSpeech => d::LowConfidenceReason::NoSpeech,
        _ => d::LowConfidenceReason::AsrConfidence,
    }
}

fn phone_error(e: Option<d::PhoneError>) -> spb::PhoneError {
    match e {
        None => spb::PhoneError::None,
        Some(d::PhoneError::Substitution) => spb::PhoneError::Substitution,
        Some(d::PhoneError::Deletion) => spb::PhoneError::Deletion,
        Some(d::PhoneError::Insertion) => spb::PhoneError::Insertion,
        Some(d::PhoneError::Distortion) => spb::PhoneError::Distortion,
    }
}

fn word_score(w: &d::WordScore) -> spb::WordScore {
    spb::WordScore {
        text: w.text.clone(),
        start_ms: w.start_ms,
        end_ms: w.end_ms,
        score_0_100: u32::from(w.score_0_100),
        stress: w.stress.map(|s| spb::StressScore {
            expected_syllable: u32::from(s.expected_syllable),
            detected_syllable: u32::from(s.detected_syllable),
            correct: s.correct,
            syllable_count: u32::from(s.syllable_count),
            confidence: s.confidence,
        }),
        phones: w
            .phones
            .iter()
            .map(|p| spb::PhoneScore {
                expected: p.expected.as_str().to_owned(),
                recognized: p.recognized.map(|q| q.as_str().to_owned()),
                start_ms: p.start_ms,
                end_ms: p.end_ms,
                gop: p.gop,
                score_0_100: u32::from(p.score_0_100),
                error: phone_error(p.error) as i32,
                confidence: p.confidence,
                level: clearspeak_proto::phase5a::level_to_proto(p.level),
                p_accented: p.p_accented,
                p_wrong: p.p_wrong,
            })
            .collect(),
    }
}

fn prosody(p: &d::ProsodyScore) -> spb::ProsodyScore {
    spb::ProsodyScore {
        rhythm_npvi: p.rhythm_npvi,
        intonation_0_100: p.intonation_0_100.map(u32::from),
        sentence_stress_0_100: p.sentence_stress_0_100.map(u32::from),
        score_0_100: Some(u32::from(p.score_0_100)),
        lexical_stress_0_100: p.lexical_stress_0_100.map(u32::from),
        rhythm_0_100: p.rhythm_0_100.map(u32::from),
        reference_npvi: p.reference_npvi,
    }
}

/// Domain result to the wire.
pub fn result_to_proto(r: &d::FreeSpeechResult) -> pb::FreeSpeechResult {
    pb::FreeSpeechResult {
        attempt_id: r.attempt_id.to_string(),
        model_version: r.model_version.clone(),
        asr_model_version: r.asr_model_version.clone(),
        task: task_to_proto(r.task) as i32,
        audio_quality: Some(spb::AudioQuality {
            snr_db: r.audio_quality.snr_db,
            clipped: r.audio_quality.clipped,
            too_short: r.audio_quality.too_short,
        }),
        duration_ms: r.duration_ms,
        transcript: r.transcript.clone(),
        words: r
            .words
            .iter()
            .map(|w| pb::FreeSpeechWord {
                text: w.text.clone(),
                start_ms: w.start_ms,
                end_ms: w.end_ms,
                asr_confidence: w.asr_confidence,
                score: w.score.as_ref().map(word_score),
            })
            .collect(),
        low_confidence_regions: r
            .low_confidence_regions
            .iter()
            .map(|g| pb::LowConfidenceRegion {
                start_ms: g.start_ms,
                end_ms: g.end_ms,
                word_start: g.word_start,
                word_end: g.word_end,
                reason: reason_to_proto(g.reason) as i32,
            })
            .collect(),
        prosody: r.prosody.as_ref().map(prosody),
        fluency: Some(pb::FluencyMetrics {
            speech_rate_wpm: r.fluency.speech_rate_wpm,
            articulation_rate_sps: r.fluency.articulation_rate_sps,
            pause_count: r.fluency.pause_count,
            long_pause_count: r.fluency.long_pause_count,
            mean_pause_ms: r.fluency.mean_pause_ms,
            filled_pause_count: r.fluency.filled_pause_count,
        }),
        scored_word_ratio: r.scored_word_ratio,
        overall_0_100: r.overall_0_100.map(u32::from),
        intelligibility: r
            .intelligibility
            .as_ref()
            .map(|i| pb::IntelligibilityScore {
                score_0_100: u32::from(i.score_0_100),
                ci_low_0_100: u32::from(i.ci_low_0_100),
                ci_high_0_100: u32::from(i.ci_high_0_100),
                model_version: i.model_version.clone(),
                calibration: match i.calibration {
                    d::IntelligibilityCalibration::So762Proxy => {
                        pb::IntelligibilityCalibration::So762Proxy
                    }
                    d::IntelligibilityCalibration::ListenerPanel => {
                        pb::IntelligibilityCalibration::ListenerPanel
                    }
                } as i32,
                reliable: i.reliable,
            }),
        is_partial: r.is_partial,
    }
}

/// Error from [`result_from_proto`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid FreeSpeechResult on the wire: {0}")]
pub struct WireError(pub String);

fn u8_of(v: u32, field: &str) -> Result<u8, WireError> {
    u8::try_from(v)
        .ok()
        .filter(|v| *v <= 100)
        .ok_or_else(|| WireError(format!("{field} = {v}")))
}

fn word_from_proto(w: &spb::WordScore) -> Result<d::WordScore, WireError> {
    let phone = |s: &str| {
        s.parse::<d::Phoneme>()
            .map_err(|_| WireError(format!("phone {s:?}")))
    };
    Ok(d::WordScore {
        text: w.text.clone(),
        start_ms: w.start_ms,
        end_ms: w.end_ms,
        score_0_100: u8_of(w.score_0_100, "word score")?,
        stress: w.stress.map(|s| d::StressScore {
            expected_syllable: s.expected_syllable.min(255) as u8,
            detected_syllable: s.detected_syllable.min(255) as u8,
            correct: s.correct,
            syllable_count: s.syllable_count.min(255) as u8,
            confidence: s.confidence,
        }),
        phones: w
            .phones
            .iter()
            .map(|p| {
                Ok(d::PhoneScore {
                    expected: phone(&p.expected)?,
                    recognized: p.recognized.as_deref().map(phone).transpose()?,
                    start_ms: p.start_ms,
                    end_ms: p.end_ms,
                    gop: p.gop,
                    score_0_100: u8_of(p.score_0_100, "phone score")?,
                    error: match spb::PhoneError::try_from(p.error).unwrap_or(spb::PhoneError::None)
                    {
                        spb::PhoneError::None => None,
                        spb::PhoneError::Substitution => Some(d::PhoneError::Substitution),
                        spb::PhoneError::Deletion => Some(d::PhoneError::Deletion),
                        spb::PhoneError::Insertion => Some(d::PhoneError::Insertion),
                        spb::PhoneError::Distortion => Some(d::PhoneError::Distortion),
                    },
                    confidence: p.confidence,
                    level: clearspeak_proto::phase5a::level_from_proto(p.level),
                    p_accented: p.p_accented,
                    p_wrong: p.p_wrong,
                })
            })
            .collect::<Result<_, WireError>>()?,
    })
}

/// Wire result to the domain (for the api-gateway, which stores it as jsonb).
pub fn result_from_proto(r: &pb::FreeSpeechResult) -> Result<d::FreeSpeechResult, WireError> {
    let aq = r.audio_quality.unwrap_or_default();
    let fl = r.fluency.unwrap_or_default();
    let opt_u8 = |v: Option<u32>, f: &str| v.map(|v| u8_of(v, f)).transpose();
    Ok(d::FreeSpeechResult {
        attempt_id: r
            .attempt_id
            .parse()
            .map_err(|_| WireError(format!("attempt_id {:?}", r.attempt_id)))?,
        model_version: r.model_version.clone(),
        asr_model_version: r.asr_model_version.clone(),
        task: task_from_proto(r.task),
        audio_quality: d::AudioQuality {
            snr_db: aq.snr_db,
            clipped: aq.clipped,
            too_short: aq.too_short,
        },
        duration_ms: r.duration_ms,
        transcript: r.transcript.clone(),
        words: r
            .words
            .iter()
            .map(|w| {
                Ok(d::FreeSpeechWord {
                    text: w.text.clone(),
                    start_ms: w.start_ms,
                    end_ms: w.end_ms,
                    asr_confidence: w.asr_confidence,
                    score: w.score.as_ref().map(word_from_proto).transpose()?,
                })
            })
            .collect::<Result<_, WireError>>()?,
        low_confidence_regions: r
            .low_confidence_regions
            .iter()
            .map(|g| d::LowConfidenceRegion {
                start_ms: g.start_ms,
                end_ms: g.end_ms,
                word_start: g.word_start,
                word_end: g.word_end,
                reason: reason_from_proto(g.reason),
            })
            .collect(),
        prosody: r
            .prosody
            .map(|p| -> Result<_, WireError> {
                Ok(d::ProsodyScore {
                    score_0_100: u8_of(p.score_0_100.unwrap_or(0), "prosody")?,
                    rhythm_npvi: p.rhythm_npvi,
                    intonation_0_100: opt_u8(p.intonation_0_100, "intonation")?,
                    lexical_stress_0_100: opt_u8(p.lexical_stress_0_100, "lexical stress")?,
                    sentence_stress_0_100: opt_u8(p.sentence_stress_0_100, "sentence stress")?,
                    rhythm_0_100: opt_u8(p.rhythm_0_100, "rhythm")?,
                    reference_npvi: p.reference_npvi,
                })
            })
            .transpose()?,
        fluency: d::FluencyMetrics {
            speech_rate_wpm: fl.speech_rate_wpm,
            articulation_rate_sps: fl.articulation_rate_sps,
            pause_count: fl.pause_count,
            long_pause_count: fl.long_pause_count,
            mean_pause_ms: fl.mean_pause_ms,
            filled_pause_count: fl.filled_pause_count,
        },
        scored_word_ratio: r.scored_word_ratio,
        overall_0_100: opt_u8(r.overall_0_100, "overall")?,
        intelligibility: r
            .intelligibility
            .as_ref()
            .map(|i| -> Result<_, WireError> {
                Ok(d::IntelligibilityScore {
                    score_0_100: u8_of(i.score_0_100, "intelligibility")?,
                    ci_low_0_100: u8_of(i.ci_low_0_100, "ci_low")?,
                    ci_high_0_100: u8_of(i.ci_high_0_100, "ci_high")?,
                    model_version: i.model_version.clone(),
                    calibration: match pb::IntelligibilityCalibration::try_from(i.calibration) {
                        Ok(pb::IntelligibilityCalibration::ListenerPanel) => {
                            d::IntelligibilityCalibration::ListenerPanel
                        }
                        _ => d::IntelligibilityCalibration::So762Proxy,
                    },
                    reliable: i.reliable,
                })
            })
            .transpose()?,
        is_partial: r.is_partial,
    })
}
