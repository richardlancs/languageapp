//! First-pass offline scoring: the phone-level half of the server pipeline
//! (`crates/scoring/src/scorer.rs`) without prosody.
//!
//! audio -> `clearspeak_audio::normalise` (the same validation and silence trim
//! the api-gateway applies before scoring) -> [`LocalModel`] -> CTC alignment
//! and GOP (`clearspeak-speech`) -> classifier (`clearspeak-mdd`) ->
//! free decode and utterance check -> `ScoringResult` with the server's
//! strict score mapping (`clearspeak-strict`, default strictness). Prosody
//! (stress, rhythm, intonation) is left to the server re-score.

use clearspeak_domain::{
    AudioQuality, PhoneScore, PhoneToken, ScoringResult, Strictness, UtteranceStatus, WordScore,
};
use clearspeak_mdd::Classifier;
use clearspeak_speech::SpeechError;
use clearspeak_speech::align::Emission;
use clearspeak_speech::gop::align_utterance;
use clearspeak_speech::lexicon::{Lexicon, parse_phones};
use clearspeak_speech::recognise::{forced_vs_free_with, recognise};
use clearspeak_speech::text::{TextWord, lexicon_key, pronounce, tokenize};
use clearspeak_speech::tokens::PhoneVocab;
use clearspeak_speech::variants::segment_features;
use clearspeak_strict as strict;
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
        // The server's default; the device has no strictness setting yet.
        let strictness = Strictness::default();
        let table = strict::table(strictness);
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
            utterance_check: Some(strict::no_speech(words.len()).check),
            strictness: Some(strictness),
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
        let seg = (!segment.is_empty()).then_some(segment.as_slice());
        let free = recognise(&em, &self.vocab);
        let evidence =
            forced_vs_free_with(&aligned, &free, &em, &self.vocab, &table.evidence_config());
        let outcome = strict::check_utterance(aligned.phones.len(), &free, &evidence, table);
        let levels = if self.classifier.is_three_level() {
            strict::levels_v3(&self.classifier, &features, seg, l1, strictness, table)
        } else {
            let verdicts = self.classifier.classify_utterance(&features, seg, l1);
            strict::levels_for(&self.classifier, &verdicts, &features, table)
        };
        for (p, lv) in aligned.phones.iter().zip(&levels) {
            out_words[p.word].phones.push(PhoneScore {
                expected: p.token.phoneme,
                recognized: lv.recognized,
                start_ms: p.start_ms(),
                end_ms: p.end_ms(),
                gop: p.features.gop,
                score_0_100: lv.score,
                error: lv.error,
                confidence: lv.confidence.clamp(0.0, 1.0),
                level: Some(lv.level),
                p_accented: Some(lv.p_accented),
                p_wrong: Some(lv.p_wrong),
            });
        }
        for (w, e) in out_words.iter_mut().zip(&evidence) {
            strict::add_insertions(&mut w.phones, &e.insertions, table);
        }
        for w in &mut out_words {
            w.score_0_100 = strict::word_score(&w.phones, table);
            w.start_ms = w.phones.iter().map(|p| p.start_ms).min().unwrap_or(0);
            w.end_ms = w.phones.iter().map(|p| p.end_ms).max().unwrap_or(0);
        }
        let status = outcome.check.status;
        if status != UtteranceStatus::Matched {
            out_words = out_words
                .into_iter()
                .zip(&outcome.covered)
                .filter_map(|(w, c)| c.then_some(w))
                .collect();
        }
        let overall_0_100 = strict::overall(&out_words, status, table);
        let result = ScoringResult {
            attempt_id,
            model_version: self.model_version.clone(),
            audio_quality: quality,
            words: out_words,
            prosody: None,
            overall_0_100,
            utterance_check: Some(outcome.check),
            strictness: Some(strictness),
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
    fn phones_carry_strict_levels() {
        use crate::model::FakeModel;
        use clearspeak_domain::Phoneme;
        let phones = [Phoneme::Th, Phoneme::Ih, Phoneme::Ng, Phoneme::K];
        let mut script = vec![None, None];
        for p in phones {
            script.extend([Some(FakeModel::token(p)), Some(FakeModel::token(p))]);
        }
        script.resize(200, None);
        let scorer =
            OfflineScorer::new(FakeModel::shared(script), Classifier::threshold_baseline())
                .unwrap();
        let tokens: Vec<PhoneToken> = phones
            .iter()
            .map(|&phoneme| PhoneToken {
                phoneme,
                stress: None,
            })
            .collect();
        let mut samples = vec![0.0f32; 16_000];
        for (i, s) in samples.iter_mut().enumerate() {
            *s = 0.3 * (i as f32 * 0.07).sin();
        }
        let r = scorer
            .score(
                Uuid::nil(),
                &samples,
                &[vec![tokens]],
                &["think".into()],
                None,
            )
            .unwrap();
        assert_eq!(r.strictness, Some(Strictness::Clear));
        assert_eq!(
            r.utterance_check.as_ref().map(|c| c.status),
            Some(UtteranceStatus::Matched)
        );
        let ps = &r.words[0].phones;
        assert_eq!(ps.len(), 4);
        for p in ps {
            assert!(p.level.is_some() && p.p_accented.is_some() && p.p_wrong.is_some());
        }
        let t = strict::table(Strictness::Clear);
        assert_eq!(r.words[0].score_0_100, strict::word_score(ps, t));
        assert_eq!(
            r.overall_0_100,
            strict::overall(&r.words, UtteranceStatus::Matched, t)
        );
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
