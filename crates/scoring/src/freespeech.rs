//! Adapter: the read-speech [`Scorer`](crate::Scorer) as the free-speech pipeline's segment scorer.

use std::sync::Arc;

use crate::ScoreInput;

/// The read-speech scorer as the free-speech pipeline's `SegmentScorer`
/// (the impl lives here because `clearspeak-freespeech` cannot depend on this crate).
pub struct ReadSpeech(pub Arc<crate::Scorer>);

impl clearspeak_freespeech::SegmentScorer for ReadSpeech {
    fn model_version(&self) -> String {
        self.0.model_version()
    }
    fn knows_word(&self, word: &str) -> bool {
        self.0.plan(word, &[]).is_ok_and(|p| p.len() == 1)
    }
    fn syllables(&self, word: &str) -> Option<u32> {
        self.0.syllables(word)
    }
    fn score_segment(
        &self,
        r: &clearspeak_freespeech::SegmentRequest<'_>,
    ) -> Result<clearspeak_domain::ScoringResult, clearspeak_freespeech::SegmentError> {
        use clearspeak_freespeech::SegmentError;
        let input = ScoreInput {
            attempt_id: r.attempt_id,
            samples: r.samples.to_vec(),
            text: r.text.into(),
            l1: r.l1.map(str::to_owned),
            ..Default::default()
        };
        self.0.score(&input).map_err(|e| match e {
            crate::ScoreError::InvalidArgument(m) => SegmentError::Rejected(m),
            crate::ScoreError::Internal(m) => SegmentError::Failed(m),
        })
    }
}
