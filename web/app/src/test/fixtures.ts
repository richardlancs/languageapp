import type { FeedbackTip, ScoringResult } from '../api/types';

/** The AttemptScored example from openapi.yaml, plus a second word. */
export const RESULT: ScoringResult = {
  attempt_id: '0b7e6f1e-2f43-4d7a-9a51-3f0f6f1d2c10',
  model_version: 'scoring-v1.0.0',
  audio_quality: { snr_db: 24.5, clipped: false, too_short: false },
  words: [
    {
      text: 'think',
      start_ms: 120,
      end_ms: 540,
      score_0_100: 62,
      stress: null,
      phones: [
        { expected: 'TH', recognized: 'S', start_ms: 120, end_ms: 230, gop: -3.25, score_0_100: 18, error: 'substitution', confidence: 0.88, level: null, p_accented: null, p_wrong: null },
        { expected: 'IH', recognized: 'IH', start_ms: 230, end_ms: 340, gop: -0.5, score_0_100: 91, error: null, confidence: 0.75, level: null, p_accented: null, p_wrong: null },
        { expected: 'NG', recognized: 'NG', start_ms: 340, end_ms: 450, gop: -0.75, score_0_100: 84, error: null, confidence: 0.75, level: null, p_accented: null, p_wrong: null },
        { expected: 'K', recognized: null, start_ms: 450, end_ms: 540, gop: -5.0, score_0_100: 5, error: 'deletion', confidence: 0.62, level: null, p_accented: null, p_wrong: null },
      ],
    },
    {
      text: 'sink',
      start_ms: 700,
      end_ms: 1100,
      score_0_100: 80,
      stress: null,
      phones: [
        { expected: 'S', recognized: 'S', start_ms: 700, end_ms: 800, gop: -0.4, score_0_100: 90, error: null, confidence: 0.9, level: null, p_accented: null, p_wrong: null },
        { expected: 'IH', recognized: 'IY', start_ms: 800, end_ms: 900, gop: -1.8, score_0_100: 55, error: 'distortion', confidence: 0.7, level: null, p_accented: null, p_wrong: null },
        { expected: 'NG', recognized: 'NG', start_ms: 900, end_ms: 1000, gop: -0.6, score_0_100: 85, error: null, confidence: 0.3, level: null, p_accented: null, p_wrong: null },
        { expected: 'K', recognized: 'K', start_ms: 1000, end_ms: 1100, gop: -0.5, score_0_100: 88, error: null, confidence: 0.8, level: null, p_accented: null, p_wrong: null },
      ],
    },
  ],
  prosody: null,
  overall_0_100: 62,
  utterance_check: null,
  strictness: null,
};

export const TIPS: FeedbackTip[] = [
  { skill_id: 'phone:IH', word_index: 1, phone_index: 1, severity: 'minor', message: 'Keep the IH short and relaxed.' },
  { skill_id: 'phone:TH', word_index: 0, phone_index: 0, severity: 'major', message: 'Put the tip of your tongue between your teeth for "th".' },
  { skill_id: 'phone:K', word_index: 0, phone_index: 3, severity: 'info', message: 'Finish the word with a clear K.' },
];
