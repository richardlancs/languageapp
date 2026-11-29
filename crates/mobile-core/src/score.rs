//! First-pass offline scoring: the phone-level half of the server pipeline
//! (`crates/scoring/src/scorer.rs`) without prosody.
//!
//! audio -> `clearspeak_audio::normalise` (the same validation and silence trim
//! the api-gateway applies before scoring) -> [`LocalModel`] -> CTC alignment
//! and GOP (`clearspeak-speech`) -> classifier (`clearspeak-mdd`) ->
//! `ScoringResult` with the server's score mapping. Prosody (stress, rhythm,
//! intonation) is left to the server re-score.

use clearspeak_domain::{AudioQuality, PhoneScore, PhoneToken, ScoringResult, WordScore};
use clearspeak_mdd::Classifier;
use clearspeak_speech::SpeechError;
use clearspeak_speech::align::Emission;
use clearspeak_speech::gop::align_utterance;
use clearspeak_speech::lexicon::{Lexicon, parse_phones};
use clearspeak_speech::text::{TextWord, lexicon_key, pronounce, tokenize};
use clearspeak_speech::tokens::PhoneVocab;
use clearspeak_speech::variants::segment_features;
use uuid::Uuid;

use crate::CoreError;
use crate::model::LocalModel;

/// wav2vec2's conv front end needs 400 samples for one frame.
const MIN_SAMPLES: usize = 400;

/// Expected phones for one word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedPhones {
    /// The word as written.
    pub text: String,
    /// ARPAbet phones (vowels may carry a stress digit).
    pub phones: Vec<String>,
}

fn invalid(e: impl std::fmt::Display) -> CoreError {
    CoreError::Item {
        reason: e.to_string(),
    }
}

/// Words with pronunciation variants, as `Scorer::plan` builds them: words
/// come from `text`; an override replaces the lexicon for the first unused
/// text word with the same key; with empty `text` the overrides are the words.
pub(crate) fn plan(
    lexicon: &Lexicon,
    text: &str,
    expected: &[ExpectedPhones],
) -> Result<Vec<Vec<Vec<PhoneToken>>>, CoreError> {
    let parse = |e: &ExpectedPhones| -> Result<Vec<PhoneToken>, CoreError> {
        parse_phones(&e.phones.join(" ")).map_err(|reason| {
            invalid(SpeechError::InvalidPhones {
                word: e.text.clone(),
                reason,
            })
        })
    };
    let mut overrides: Vec<(String, &ExpectedPhones, bool)> = expected
        .iter()
        .map(|e| (lexicon_key(&e.text), e, false))
        .collect();
    let words: Vec<TextWord> = tokenize(text);
    if words.is_empty() {
        if expected.is_empty() {
            return Err(invalid(SpeechError::EmptyText));
        }
        return expected.iter().map(|e| Ok(vec![parse(e)?])).collect();
    }
    let mut out = Vec::with_capacity(words.len());
    for w in &words {
        let hit = overrides
            .iter_mut()
            .find(|(k, _, used)| !used && *k == w.key);
        out.push(match hit {
            Some((_, e, used)) => {
                *used = true;
                vec![parse(e)?]
            }
            None => pronounce(lexicon, w).map_err(invalid)?,
        });
    }
    if let Some((_, e, _)) = overrides.iter().find(|(_, _, used)| !used) {
        return Err(invalid(format!(
            "expected word {:?} does not match any word of the item text",
            e.text
        )));
    }
    Ok(out)
}

/// Phone score from the classifier's error probability (server mapping).
fn phone_score(p_error: f32) -> u8 {
    (100.0 * (1.0 - p_error.clamp(0.0, 1.0))).round() as u8
}

/// Rounded mean of 0-100 scores (0 for none).
fn mean_score(s: &[u8]) -> u8 {
    if s.is_empty() {
        return 0;
    }
    let sum: u32 = s.iter().map(|&v| u32::from(v)).sum();
    ((sum as f32 / s.len() as f32).round() as u32).min(100) as u8
}

/// The phone-scoring pipeline over a [`LocalModel`].
pub(crate) struct OfflineScorer {
    pub model: std::sync::Arc<dyn LocalModel>,
    pub model_version: String,
    vocab: PhoneVocab,
    vocab_size: usize,
    classifier: Classifier,
}

impl OfflineScorer {
    pub fn new(
        model: std::sync::Arc<dyn LocalModel>,
        classifier: Classifier,
    ) -> Result<Self, CoreError> {
        let v = model.vocab();
        let vocab =
            PhoneVocab::new(v.blank_id as usize, &v.labels).map_err(|e| CoreError::Model {
                reason: e.to_string(),
            })?;
        let model_version = format!("{}+{}", model.version(), classifier.version());
        Ok(Self {
            model,
            model_version,
            vocab,
            vocab_size: v.labels.len(),
            classifier,
        })
    }

    /// Score normalised 16 kHz samples against planned words.
    pub fn score(
        &self,
        attempt_id: Uuid,
        samples: &[f32],
        words: &[Vec<Vec<PhoneToken>>],
        texts: &[String],
        l1: Option<&str>,
    ) -> Result<ScoringResult, CoreError> {
        let mut quality = clearspeak_speech::audio::quality(samples);
        let empty = |quality: AudioQuality| ScoringResult {
            attempt_id,
            model_version: self.model_version.clone(),
            audio_quality: AudioQuality {
                too_short: true,
                ..quality
            },
            words: Vec::new(),
            prosody: None,
            utterance_check: None,
            strictness: None,
            overall_0_100: 0,
        };
        if quality.too_short || samples.len() < MIN_SAMPLES {
            return Ok(empty(quality));
        }
        let lp = self.model.log_posteriors(samples.to_vec())?;
        let (frames, vocab) = (lp.frames as usize, lp.vocab as usize);
        if lp.data.len() != frames * vocab || vocab != self.vocab_size {
            return Err(CoreError::Model {
                reason: format!(
                    "posteriors shape {frames}x{vocab} with {} values (vocabulary has {})",
                    lp.data.len(),
                    self.vocab_size
                ),
            });
        }
        let em = Emission::new(&lp.data, frames, vocab);
        let aligned = match align_utterance(&em, &self.vocab, words) {
            Ok(a) => a,
            Err(SpeechError::TooShort { .. }) => {
                quality.too_short = true;
                return Ok(empty(quality));
            }
            Err(e) => return Err(invalid(e)),
        };
        let mut out_words: Vec<WordScore> = texts
            .iter()
            .map(|t| WordScore {
                text: t.clone(),
                start_ms: 0,
                end_ms: 0,
                score_0_100: 0,
                stress: None,
                phones: Vec::new(),
            })
            .collect();
        let features: Vec<_> = aligned.phones.iter().map(|p| p.features.clone()).collect();
        let segment = if self.classifier.uses_segment_features() {
            let tokens: Vec<PhoneToken> = aligned.phones.iter().map(|p| p.token).collect();
            let spans: Vec<(usize, usize)> = aligned
                .phones
                .iter()
                .map(|p| (p.start_frame, p.end_frame))
                .collect();
            segment_features(&em, &self.vocab, &tokens, &spans)
        } else {
            Vec::new()
        };
        let verdicts = self.classifier.classify_utterance(
            &features,
            (!segment.is_empty()).then_some(segment.as_slice()),
            l1,
        );
        for (p, v) in aligned.phones.iter().zip(&verdicts) {
            let p_error = if v.p_error.is_finite() {
                v.p_error.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let confidence = if v.confidence.is_finite() {
                v.confidence.clamp(0.0, 1.0)
            } else {
                0.0
            };
            out_words[p.word].phones.push(PhoneScore {
                expected: p.token.phoneme,
                recognized: v.recognized,
                start_ms: p.start_ms(),
                end_ms: p.end_ms(),
                gop: p.features.gop,
                score_0_100: phone_score(p_error),
                error: v.error,
                confidence,
                level: None,
                p_accented: None,
                p_wrong: None,
            });
        }
        let mut all = Vec::new();
        for w in &mut out_words {
            let scores: Vec<u8> = w.phones.iter().map(|p| p.score_0_100).collect();
            w.score_0_100 = mean_score(&scores);
            w.start_ms = w.phones.first().map_or(0, |p| p.start_ms);
            w.end_ms = w.phones.last().map_or(0, |p| p.end_ms);
            all.extend(scores);
        }
        let result = ScoringResult {
            attempt_id,
            model_version: self.model_version.clone(),
            audio_quality: quality,
            words: out_words,
            prosody: None,
            overall_0_100: mean_score(&all),
            utterance_check: None,
            strictness: None,
        };
        result.validate().map_err(|e| CoreError::Model {
            reason: e.to_string(),
        })?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_mapping_matches_the_server() {
        assert_eq!(phone_score(0.0), 100);
        assert_eq!(phone_score(0.5), 50);
        assert_eq!(phone_score(1.0), 0);
        assert_eq!(mean_score(&[100, 50]), 75);
        assert_eq!(mean_score(&[]), 0);
    }

    #[test]
    fn plan_uses_overrides_then_lexicon() {
        let lex = Lexicon::parse_cmudict("the DH AH0\nthe(2) DH IY0\n").unwrap();
        let ov = ExpectedPhones {
            text: "Zorblat".into(),
            phones: vec!["Z".into(), "AO1".into()],
        };
        let p = plan(&lex, "the zorblat", std::slice::from_ref(&ov)).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].len(), 2);
        assert_eq!(p[1].len(), 1);
        assert!(plan(&lex, "the zorblat", &[]).is_err());
        assert!(plan(&lex, "  ", &[]).is_err());
    }
}
