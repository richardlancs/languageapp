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

type Level = NonNullable<ScoringResult['words'][number]['phones'][number]['level']>;

function leveled(expected: string, level: Level, extra: { recognized?: string | null; error?: 'substitution' | 'deletion' | 'insertion' | null; confidence?: number } = {}, i = 0) {
  const p = { native: [0.02, 0.01], accented: [0.8, 0.1], wrong: [0.95, 0.9], unjudged: [0.4, 0.2] }[level];
  return {
    expected,
    recognized: extra.recognized === undefined ? expected : extra.recognized,
    start_ms: i * 100,
    end_ms: i * 100 + 100,
    gop: -1,
    score_0_100: { native: 94, accented: 68, wrong: 20, unjudged: 60 }[level],
    error: extra.error ?? null,
    // Low on purpose: a Phase 5A verdict must not be hidden by the old confidence cut-off.
    confidence: extra.confidence ?? 0.3,
    level,
    p_accented: p[0],
    p_wrong: p[1],
  } as ScoringResult['words'][number]['phones'][number];
}

/** A strong accent read of the right sentence: some close sounds, one wrong, one missing, one not judged. */
export const STRONG_ACCENT: ScoringResult = {
  ...RESULT,
  attempt_id: '5a5a5a5a-2f43-4d7a-9a51-3f0f6f1d2c11',
  model_version: 'scoring-v2.0.0',
  words: [
    {
      text: 'think',
      start_ms: 0,
      end_ms: 400,
      score_0_100: 45,
      stress: null,
      phones: [
        leveled('TH', 'wrong', { recognized: 'S', error: 'substitution' }, 0),
        leveled('IH', 'accented', {}, 1),
        leveled('NG', 'native', {}, 2),
        leveled('K', 'wrong', { recognized: null, error: 'deletion' }, 3),
      ],
    },
    {
      text: 'sink',
      start_ms: 500,
      end_ms: 900,
      score_0_100: 60,
      stress: null,
      phones: [
        leveled('S', 'native', {}, 5),
        leveled('IH', 'accented', {}, 6),
        leveled('NG', 'unjudged', {}, 7),
        leveled('K', 'native', {}, 8),
      ],
    },
  ],
  overall_0_100: 48,
  utterance_check: { status: 'matched', target_coverage_0_1: 0.98, recognised_phones: null, recognised_text: null },
  strictness: 'clear',
};

/** A clean read where every sound is native. */
export const ALL_NATIVE: ScoringResult = {
  ...STRONG_ACCENT,
  overall_0_100: 94,
  words: STRONG_ACCENT.words.map((w) => ({ ...w, phones: w.phones.map((p, i) => leveled(p.expected, 'native', {}, i)) })),
};

export const withCheck = (r: ScoringResult, status: 'matched' | 'partial' | 'off_target' | 'no_speech'): ScoringResult => ({
  ...r,
  overall_0_100: status === 'matched' ? r.overall_0_100 : 0,
  utterance_check: { status, target_coverage_0_1: status === 'matched' ? 1 : 0.3, recognised_phones: null, recognised_text: null },
});
