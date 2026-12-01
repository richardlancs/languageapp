//! Deterministic pipeline tests: scripted `FakeAsr` + a fake read-speech scorer.

use std::collections::HashSet;
use std::sync::Arc;

use clearspeak_asr::FakeAsr;
use clearspeak_domain::{
    Accent, AsrWord, AudioQuality, FreeSpeechResult, FreeSpeechTask, LowConfidenceReason,
    PhoneScore, Phoneme, ProsodyScore, ScoringResult, WordScore,
};
use uuid::Uuid;

use crate::backend::{SegmentError, SegmentRequest, SegmentScorer};
use crate::pipeline::{Meta, Pipeline};
use crate::stream::StreamSession;
use crate::{FreeSpeechConfig, FreeSpeechError};

/// Knows a fixed word list. Spreads the run's words evenly over the slice.
/// `bad` scores 3, `glitch` is aligned to the slice start (wrong place),
/// `reject` makes the run rejected, `boom` fails the model.
pub(crate) struct FakeScorer {
    known: HashSet<&'static str>,
}

pub(crate) const VOCAB: &[&str] = &[
    "i", "think", "the", "weather", "is", "really", "lovely", "today", "we", "went", "to", "park",
    "and", "played", "with", "a", "dog", "bad", "glitch", "reject", "boom", "my", "friend", "said",
    "it", "was", "fun", "yes", "no",
];

impl FakeScorer {
    pub(crate) fn new() -> Self {
        Self {
            known: VOCAB.iter().copied().collect(),
        }
    }
}

impl SegmentScorer for FakeScorer {
    fn model_version(&self) -> String {
        "fake-scorer".into()
    }
    fn knows_word(&self, word: &str) -> bool {
        self.known.contains(word)
    }
    fn score_segment(&self, r: &SegmentRequest<'_>) -> Result<ScoringResult, SegmentError> {
        let words: Vec<&str> = r.text.split(' ').collect();
        if words.contains(&"boom") {
            return Err(SegmentError::Failed("model exploded".into()));
        }
        if words.contains(&"reject") {
            return Err(SegmentError::Rejected("cannot plan".into()));
        }
        let dur = (r.samples.len() / 16) as u32;
        let n = words.len() as u32;
        let out = words
            .iter()
            .enumerate()
            .map(|(k, w)| {
                let k = k as u32;
                let (s, e) = if *w == "glitch" {
                    (0, 20)
                } else {
                    (k * dur / n, (k + 1) * dur / n)
                };
                let score = if *w == "bad" {
                    3
                } else {
                    50 + (w.len() as u8 * 7) % 50
                };
                WordScore {
                    text: w.to_string(),
                    start_ms: s,
                    end_ms: e,
                    score_0_100: score,
                    stress: None,
                    phones: vec![PhoneScore {
                        expected: Phoneme::Ah,
                        recognized: Some(Phoneme::Ah),
                        start_ms: s,
                        end_ms: e,
                        gop: -1.0,
                        score_0_100: score,
                        error: None,
                        confidence: 0.95,
                        level: None,
                        p_accented: None,
                        p_wrong: None,
                    }],
                }
            })
            .collect();
        Ok(ScoringResult {
            attempt_id: r.attempt_id,
            model_version: "fake-scorer".into(),
            audio_quality: AudioQuality {
                snr_db: 30.0,
                clipped: false,
                too_short: false,
            },
            words: out,
            prosody: Some(ProsodyScore {
                score_0_100: 70,
                rhythm_npvi: Some(50.0),
                intonation_0_100: None,
                lexical_stress_0_100: Some(80),
                sentence_stress_0_100: None,
                rhythm_0_100: Some(60),
                reference_npvi: None,
            }),
            overall_0_100: 70,
            utterance_check: None,
            strictness: None,
        })
    }
}

/// Builds synthetic answers and the matching ASR timeline.
#[derive(Default)]
pub(crate) struct Answer {
    pub(crate) samples: Vec<f32>,
    pub(crate) words: Vec<AsrWord>,
}

impl Answer {
    fn now(&self) -> u32 {
        (self.samples.len() / 16) as u32
    }
    fn tone(&mut self, ms: u32, amp: f32) {
        let n = (ms * 16) as usize;
        let base = self.samples.len();
        for i in 0..n {
            let x = ((base + i) as f32 * 0.07).sin() * amp;
            self.samples.push(x.clamp(-1.0, 1.0));
        }
    }
    pub(crate) fn word(&mut self, w: &str, ms: u32, conf: f32) -> &mut Self {
        let s = self.now();
        self.tone(ms, 0.3);
        self.words.push(AsrWord {
            text: w.into(),
            start_ms: s,
            end_ms: s + ms,
            confidence: conf,
        });
        self
    }
    fn clipped_word(&mut self, w: &str, ms: u32) -> &mut Self {
        let s = self.now();
        self.tone(ms, 4.0);
        self.words.push(AsrWord {
            text: w.into(),
            start_ms: s,
            end_ms: s + ms,
            confidence: 0.9,
        });
        self
    }
    pub(crate) fn gap(&mut self, ms: u32) -> &mut Self {
        let n = (ms * 16) as usize;
        let base = self.samples.len();
        for i in 0..n {
            self.samples.push(0.0005 * ((base + i) as f32 * 1.3).sin());
        }
        self
    }
    /// ASR word over silence (hallucination).
    fn ghost(&mut self, w: &str, ms: u32) -> &mut Self {
        let s = self.now();
        self.gap(ms);
        self.words.push(AsrWord {
            text: w.into(),
            start_ms: s,
            end_ms: s + ms,
            confidence: 0.9,
        });
        self
    }
    /// Speech the ASR did not recognise.
    fn mumble(&mut self, ms: u32) -> &mut Self {
        self.tone(ms, 0.3);
        self
    }
    /// A five-word phrase (400 ms words, 100 ms gaps) and a 700 ms pause.
    pub(crate) fn phrase(&mut self, ws: [&str; 5]) -> &mut Self {
        for (i, w) in ws.iter().enumerate() {
            if i > 0 {
                self.gap(100);
            }
            self.word(w, 400, 0.9);
        }
        self.gap(700)
    }
}

pub(crate) const PHRASES: [[&str; 5]; 4] = [
    ["i", "think", "the", "weather", "is"],
    ["really", "lovely", "today", "we", "went"],
    ["to", "the", "park", "and", "played"],
    ["with", "a", "dog", "my", "friend"],
];

pub(crate) fn meta() -> Meta {
    Meta {
        attempt_id: Uuid::from_u128(7),
        task: FreeSpeechTask::OpenQuestion,
        l1: Some("zh".into()),
        target_accent: Accent::Us,
        hint: Some("Describe your weekend.".into()),
        audio_quality: AudioQuality {
            snr_db: 30.0,
            clipped: false,
            too_short: false,
        },
    }
}

fn pipeline(words: Vec<AsrWord>) -> Arc<Pipeline> {
    Arc::new(Pipeline::new(
        Arc::new(FakeAsr::with_words(words)),
        Arc::new(FakeScorer::new()),
    ))
}

/// A ~60 s answer with one of each problem.
fn sixty_seconds() -> Answer {
    let mut a = Answer::default();
    a.gap(300);
    for i in 0..18 {
        match i {
            3 => {
                // Low ASR confidence in the middle of a phrase.
                a.word("we", 400, 0.9)
                    .gap(100)
                    .word("said", 400, 0.35)
                    .gap(100);
                a.word("to", 400, 0.9)
                    .gap(100)
                    .word("the", 400, 0.9)
                    .gap(100);
                a.word("park", 400, 0.9).gap(700);
            }
            5 => {
                // Out of vocabulary.
                a.word("i", 400, 0.9)
                    .gap(100)
                    .word("zorblax", 400, 0.9)
                    .gap(100);
                a.word("think", 400, 0.9).gap(700);
            }
            7 => {
                // Clipped (noisy) phrase.
                a.clipped_word("yes", 400)
                    .gap(100)
                    .clipped_word("no", 400)
                    .gap(700);
            }
            9 => {
                // Hallucinated word over silence, and a filler.
                a.word("it", 400, 0.9)
                    .gap(100)
                    .word("um", 300, 0.9)
                    .gap(100);
                a.word("was", 400, 0.9).gap(200).ghost("fun", 400).gap(700);
            }
            11 => {
                // Misaligned word and an implausible run.
                a.word("the", 400, 0.9)
                    .gap(100)
                    .word("dog", 400, 0.9)
                    .gap(100);
                a.word("glitch", 400, 0.9).gap(700);
                a.word("bad", 400, 0.9)
                    .gap(100)
                    .word("bad", 400, 0.9)
                    .gap(100);
                a.word("bad", 400, 0.9).gap(700);
            }
            13 => {
                // Speech the ASR did not hear (its own chunk: long pauses around it).
                a.gap(1_500).mumble(1_500).gap(1_500);
            }
            _ => {
                a.phrase(PHRASES[i % PHRASES.len()]);
            }
        }
    }
    while a.now() < 60_000 {
        a.phrase(PHRASES[0]);
    }
    a
}

fn check_invariants(r: &FreeSpeechResult) {
    // Every unscored word sits in exactly one region; no scored word in any.
    for (i, w) in r.words.iter().enumerate() {
        let i = i as u32;
        let n = r
            .low_confidence_regions
            .iter()
            .filter(|g| g.word_start <= i && i < g.word_end)
            .count();
        assert_eq!(n, usize::from(w.score.is_none()), "word {i} {:?}", w.text);
    }
    assert!(
        r.low_confidence_regions
            .windows(2)
            .all(|g| g[0].end_ms <= g[1].start_ms)
    );
    assert!(r.words.windows(2).all(|w| w[0].start_ms <= w[1].start_ms));
    r.to_scoring_result().validate().unwrap();
    let scored = r.words.iter().filter(|w| w.score.is_some()).count();
    assert!((r.scored_word_ratio - scored as f32 / r.words.len().max(1) as f32).abs() < 1e-6);
}

fn reason_of(r: &FreeSpeechResult, text: &str) -> Option<LowConfidenceReason> {
    let i = r.words.iter().position(|w| w.text == text)? as u32;
    r.low_confidence_regions
        .iter()
        .find(|g| g.word_start <= i && i < g.word_end)
        .map(|g| g.reason)
}

#[tokio::test]
async fn sixty_second_answer_flags_every_problem_and_scores_the_rest() {
    let a = sixty_seconds();
    let p = pipeline(a.words.clone());
    let r = p.score_answer(meta(), a.samples.clone()).await.unwrap();
    check_invariants(&r);
    assert!(r.duration_ms >= 60_000, "{}", r.duration_ms);
    assert!(!r.is_partial);
    assert_eq!(r.model_version, "freespeech-1+fake-scorer");
    assert_eq!(r.asr_model_version, "fake-asr-1");
    assert_eq!(
        reason_of(&r, "said").unwrap(),
        LowConfidenceReason::AsrConfidence
    );
    assert_eq!(
        reason_of(&r, "zorblax").unwrap(),
        LowConfidenceReason::OutOfVocabulary
    );
    assert_eq!(
        reason_of(&r, "yes").unwrap(),
        LowConfidenceReason::AudioQuality
    );
    assert_eq!(reason_of(&r, "fun").unwrap(), LowConfidenceReason::NoSpeech);
    assert_eq!(
        reason_of(&r, "glitch").unwrap(),
        LowConfidenceReason::AlignmentFailed
    );
    assert_eq!(
        reason_of(&r, "bad").unwrap(),
        LowConfidenceReason::AlignmentFailed
    );
    // The words around an excluded word are still scored.
    let went = r.words.iter().position(|w| w.text == "said").unwrap();
    assert!(r.words[went - 1].score.is_some() && r.words[went + 1].score.is_some());
    // Fillers are counted, not scored or listed.
    assert!(r.words.iter().all(|w| w.text != "um"));
    assert_eq!(r.fluency.filled_pause_count, 1);
    // Unrecognised speech: a region with no words.
    assert!(
        r.low_confidence_regions
            .iter()
            .any(|g| g.word_start == g.word_end && g.reason == LowConfidenceReason::AsrConfidence)
    );
    // Confidence merge: phones never more confident than their word's ASR.
    for w in r.words.iter().filter(|w| w.score.is_some()) {
        for p in &w.score.as_ref().unwrap().phones {
            assert!(p.confidence <= w.asr_confidence + 1e-6);
        }
    }
    assert!(r.overall_0_100.is_some());
    assert!(r.scored_word_ratio > 0.8, "{}", r.scored_word_ratio);
    assert_eq!(r.prosody.unwrap().score_0_100, 70);
    assert!(r.fluency.pause_count > 10);
    assert!(r.fluency.speech_rate_wpm > 60.0 && r.fluency.speech_rate_wpm < 200.0);
}

#[tokio::test]
async fn streaming_partials_then_a_final_equal_to_the_batch_result() {
    let a = sixty_seconds();
    let p = pipeline(a.words.clone());
    let batch = p.score_answer(meta(), a.samples.clone()).await.unwrap();
    let mut s = StreamSession::new(p.clone(), meta(), 0);
    let mut partials: Vec<FreeSpeechResult> = Vec::new();
    // 64 KiB of PCM16 = 32 768 samples (~2 s) per message.
    for c in a.samples.chunks(32_768) {
        assert!(s.push(c));
        if let Some(r) = s.process_ready().await.unwrap() {
            assert!(r.is_partial);
            assert!(r.intelligibility.is_none());
            check_invariants(&r);
            // A partial never lags the received audio by more than one chunk.
            assert!(s.received_ms() - r.duration_ms <= 20_000 + 2_100);
            partials.push(r);
        }
    }
    assert!(partials.len() >= 5, "{}", partials.len());
    assert!(
        partials
            .windows(2)
            .all(|w| w[0].words.len() <= w[1].words.len() && w[0].duration_ms < w[1].duration_ms)
    );
    let fin = s.finish().await.unwrap();
    assert!(!fin.is_partial);
    assert_eq!(fin.words, batch.words);
    assert_eq!(fin.low_confidence_regions, batch.low_confidence_regions);
    assert_eq!(fin.overall_0_100, batch.overall_0_100);
}

#[tokio::test]
async fn silence_gives_no_words_and_no_verdict() {
    let mut a = Answer::default();
    a.gap(5_000);
    let p = pipeline(vec![]);
    let r = p.score_answer(meta(), a.samples).await.unwrap();
    assert!(r.words.is_empty() && r.low_confidence_regions.is_empty());
    assert_eq!(r.overall_0_100, None);
    assert_eq!(r.scored_word_ratio, 0.0);
    assert!(r.prosody.is_none());
}

#[tokio::test]
async fn mostly_unscored_answers_get_no_overall_score() {
    let mut a = Answer::default();
    a.gap(200);
    for w in ["i", "think", "the", "weather", "is"] {
        a.word(w, 400, 0.3).gap(100);
    }
    a.word("lovely", 400, 0.9).gap(500);
    let p = pipeline(a.words.clone());
    let r = p.score_answer(meta(), a.samples).await.unwrap();
    check_invariants(&r);
    assert_eq!(r.words.iter().filter(|w| w.score.is_some()).count(), 1);
    assert_eq!(r.overall_0_100, None);
    assert_eq!(r.low_confidence_regions.len(), 1);
    assert_eq!(
        (
            r.low_confidence_regions[0].word_start,
            r.low_confidence_regions[0].word_end
        ),
        (0, 5)
    );
}

#[tokio::test]
async fn rejected_runs_are_alignment_failures_and_model_errors_fail() {
    let mut a = Answer::default();
    a.gap(200)
        .word("i", 400, 0.9)
        .gap(100)
        .word("reject", 400, 0.9)
        .gap(800);
    a.word("lovely", 400, 0.9).gap(500);
    let p = pipeline(a.words.clone());
    let r = p.score_answer(meta(), a.samples.clone()).await.unwrap();
    check_invariants(&r);
    assert_eq!(
        reason_of(&r, "i").unwrap(),
        LowConfidenceReason::AlignmentFailed
    );
    assert!(r.words[2].score.is_some());

    let mut b = Answer::default();
    b.gap(200).word("boom", 400, 0.9).gap(500);
    let p = pipeline(b.words.clone());
    let e = p.score_answer(meta(), b.samples).await.unwrap_err();
    assert!(matches!(e, FreeSpeechError::Scoring(_)));
}

#[tokio::test]
async fn config_threshold_changes_what_is_scored() {
    let mut a = Answer::default();
    a.gap(200)
        .word("i", 400, 0.7)
        .gap(100)
        .word("think", 400, 0.9)
        .gap(500);
    let strict = Arc::new(
        Pipeline::new(
            Arc::new(FakeAsr::with_words(a.words.clone())),
            Arc::new(FakeScorer::new()),
        )
        .with_config(FreeSpeechConfig {
            min_asr_confidence: 0.8,
            ..Default::default()
        }),
    );
    let r = strict
        .score_answer(meta(), a.samples.clone())
        .await
        .unwrap();
    assert_eq!(
        reason_of(&r, "i").unwrap(),
        LowConfidenceReason::AsrConfidence
    );
    let r = pipeline(a.words.clone())
        .score_answer(meta(), a.samples)
        .await
        .unwrap();
    assert!(r.words.iter().all(|w| w.score.is_some()));
}

#[tokio::test]
async fn stream_stops_at_the_duration_limit() {
    let mut a = Answer::default();
    for _ in 0..4 {
        a.phrase(PHRASES[1]);
    }
    let p = pipeline(a.words.clone());
    let mut s = StreamSession::new(p, meta(), 5_000);
    let mut accepted = true;
    for c in a.samples.chunks(16_000) {
        accepted = s.push(c);
        if !accepted {
            break;
        }
    }
    assert!(!accepted && s.truncated());
    let r = s.finish().await.unwrap();
    assert_eq!(r.duration_ms, 5_000);
    assert!(r.words.iter().all(|w| w.start_ms < 5_000));
}

#[tokio::test]
async fn final_results_carry_intelligibility_and_partials_do_not() {
    let mut a = Answer::default();
    a.gap(300);
    for i in 0..6 {
        a.phrase(PHRASES[i % PHRASES.len()]);
    }
    let model = clearspeak_intelligibility::IntelligibilityModel::baseline();
    let p = Arc::new(
        Pipeline::new(
            Arc::new(FakeAsr::with_words(a.words.clone())),
            Arc::new(FakeScorer::new()),
        )
        .with_intelligibility(Some(Arc::new(model))),
    );
    let r = p.score_answer(meta(), a.samples.clone()).await.unwrap();
    let i = r.intelligibility.as_ref().expect("intelligibility");
    assert!(i.ci_low_0_100 <= i.score_0_100 && i.score_0_100 <= i.ci_high_0_100);
    let mut s = StreamSession::new(p, meta(), 0);
    s.push(&a.samples);
    let partial = s.process_ready().await.unwrap().expect("a chunk closed");
    assert!(partial.intelligibility.is_none());
}

/// Probes every word as one `Sh` where one `Ah` was expected.
struct AlwaysSh;

impl crate::strict::FreePhoneSource for AlwaysSh {
    fn probe(&self, _: &[f32], words: &[String]) -> Option<Vec<crate::strict::WordProbe>> {
        Some(
            words
                .iter()
                .map(|_| crate::strict::WordProbe {
                    expected: vec![Phoneme::Ah],
                    free: vec![crate::strict::FreeSpan {
                        phoneme: Phoneme::Sh,
                        start_ms: 0,
                        end_ms: 100,
                        posterior: 0.9,
                    }],
                    lr_per_frame: -3.0,
                    insertions: Vec::new(),
                })
                .collect(),
        )
    }
}

struct NoDecode;

impl crate::strict::FreePhoneSource for NoDecode {
    fn probe(&self, _: &[f32], _: &[String]) -> Option<Vec<crate::strict::WordProbe>> {
        None
    }
}

#[tokio::test]
async fn strict_check_marks_phones_the_free_decode_contradicts() {
    let mut a = Answer::default();
    a.gap(300);
    a.phrase(PHRASES[0]);
    let plain = pipeline(a.words.clone())
        .score_answer(meta(), a.samples.clone())
        .await
        .unwrap();
    let strict = Arc::new(
        Pipeline::new(
            Arc::new(FakeAsr::with_words(a.words.clone())),
            Arc::new(FakeScorer::new()),
        )
        .with_phone_source(Some(Arc::new(AlwaysSh)), crate::StrictConfig::default()),
    )
    .score_answer(meta(), a.samples.clone())
    .await
    .unwrap();
    let phones = |r: &FreeSpeechResult| {
        r.words
            .iter()
            .filter_map(|w| w.score.as_ref())
            .flat_map(|s| s.phones.clone())
            .collect::<Vec<_>>()
    };
    assert!(phones(&plain).iter().all(|p| p.level.is_none()));
    let marked = phones(&strict);
    assert!(!marked.is_empty());
    // Ah expected: the word that holds the decoded Sh is a substitution, the
    // others have no phone at all (deleted); every one is wrong, with evidence.
    assert!(
        marked
            .iter()
            .all(|p| p.level == Some(clearspeak_domain::PhoneLevel::Wrong) && p.p_wrong.is_some())
    );
    assert!(marked.iter().any(
        |p| p.error == Some(clearspeak_domain::PhoneError::Substitution)
            && p.recognized == Some(Phoneme::Sh)
    ));
    for (p, s) in plain.words.iter().zip(&strict.words) {
        if let (Some(p), Some(s)) = (&p.score, &s.score) {
            assert!(s.score_0_100 <= p.score_0_100);
        }
    }
}

#[tokio::test]
async fn strict_check_without_a_decode_changes_nothing() {
    let mut a = Answer::default();
    a.gap(300);
    a.phrase(PHRASES[1]);
    let plain = pipeline(a.words.clone())
        .score_answer(meta(), a.samples.clone())
        .await
        .unwrap();
    let with = Arc::new(
        Pipeline::new(
            Arc::new(FakeAsr::with_words(a.words.clone())),
            Arc::new(FakeScorer::new()),
        )
        .with_phone_source(Some(Arc::new(NoDecode)), crate::StrictConfig::default()),
    )
    .score_answer(meta(), a.samples.clone())
    .await
    .unwrap();
    assert_eq!(plain.words, with.words);
}

#[test]
fn previous_transcript_is_only_a_prompt_when_asked() {
    let p = pipeline(Vec::new());
    assert_eq!(
        p.next_prompt(Some("Describe your weekend."), "we went to the park"),
        Some("Describe your weekend.".into())
    );
    assert_eq!(p.next_prompt(None, "we went to the park"), None);
    let on = Pipeline::new(Arc::new(FakeAsr::default()), Arc::new(FakeScorer::new()))
        .with_previous_text_prompt(true);
    assert_eq!(
        on.next_prompt(Some("Hi."), "we went"),
        Some("Hi. we went".into())
    );
}
