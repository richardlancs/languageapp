import { describe, expect, it } from 'vitest';
import type { ProsodyDetail, ScoringResult } from '../api/types';
import { contourPath, contourSummary, endDirection, layoutAxisLabels, pitchRange, stressSentence, stressWords, wordPitch } from './prosody';

const phone = (expected: string, start: number) =>
  ({ expected, recognized: expected, start_ms: start, end_ms: start + 100, gop: 0, score_0_100: 90, error: null, confidence: 0.9, level: null, p_accented: null, p_wrong: null }) as ScoringResult['words'][number]['phones'][number];

const RESULT: ScoringResult = {
  attempt_id: 'a',
  model_version: 'm',
  audio_quality: { snr_db: 20, clipped: false, too_short: false },
  overall_0_100: 80,
  utterance_check: null,
  strictness: null,
  prosody: null,
  words: [
    { text: 'the', start_ms: 0, end_ms: 200, score_0_100: 90, stress: null, phones: [phone('DH', 0), phone('AH', 100)] },
    {
      text: 'banana',
      start_ms: 300,
      end_ms: 900,
      score_0_100: 80,
      stress: { expected_syllable: 1, detected_syllable: 0, correct: false, syllable_count: 3, confidence: 0.8 },
      phones: ['B', 'AH', 'N', 'AE', 'N', 'AH'].map((p, i) => phone(p, 300 + i * 100)),
    },
  ],
};

const DETAIL: ProsodyDetail = {
  attempt_id: 'a',
  model_version: 'p',
  frame_ms: 100,
  learner_f0_hz: [180, 190, null, 200, 210, 220, 230, 240, 250],
  reference_f0_hz: [180, 200, null, 210, 200, 190, 180, 170, 150],
  syllables: [
    { word_index: 1, syllable_index: 0, start_ms: 300, end_ms: 500, expected_stress: 0, prominence: 0.6, detected_primary: true },
    { word_index: 1, syllable_index: 1, start_ms: 500, end_ms: 700, expected_stress: 1, prominence: 0.3, detected_primary: false },
    { word_index: 1, syllable_index: 2, start_ms: 700, end_ms: 900, expected_stress: 0, prominence: 0.1, detected_primary: false },
  ],
  nuclear_stress: null,
};

describe('stressWords', () => {
  it('groups phones into syllables from the prosody detail and compares stress', () => {
    const [w] = stressWords(RESULT, DETAIL);
    expect(w.text).toBe('banana');
    expect(w.syllables.map((s) => s.label)).toEqual(['B AH', 'N AE', 'N AH']);
    expect(w.syllables.map((s) => s.expected)).toEqual([0, 1, 0]);
    expect(w.expectedIndex).toBe(1);
    expect(w.detectedIndex).toBe(0);
    expect(w.verdict).toBe('miss');
    expect(stressSentence(w)).toBe('“banana”: the stress belongs on the second of 3 syllables. You stressed the first.');
  });

  it('falls back to WordScore.stress (numbered syllables) without detail, and skips monosyllables', () => {
    const words = stressWords(RESULT, null);
    expect(words).toHaveLength(1);
    expect(words[0].syllables.map((s) => s.label)).toEqual(['1', '2', '3']);
  });

  it('shows no verdict below confidence 0.5', () => {
    const r = structuredClone(RESULT);
    r.words[1].stress!.confidence = 0.3;
    const [w] = stressWords(r, DETAIL);
    expect(w.verdict).toBe('unsure');
    expect(w.detectedIndex).toBeNull();
    expect(stressSentence(w)).toContain("We're not sure");
  });
});

describe('pitch contour helpers', () => {
  it('breaks the path at unvoiced frames', () => {
    const d = contourPath([100, 110, null, 120], (i) => i * 10, (hz) => hz);
    expect(d).toBe('M0.0 100.0 L10.0 110.0 M30.0 120.0');
  });

  it('finds the range and the end direction', () => {
    expect(pitchRange(DETAIL.learner_f0_hz, DETAIL.reference_f0_hz)).toEqual([150, 250]);
    expect(pitchRange([null], null)).toBeNull();
    expect(endDirection(DETAIL.learner_f0_hz)).toBe('rises');
    expect(endDirection(DETAIL.reference_f0_hz)).toBe('falls');
    expect(endDirection([200, 201, 199, 200])).toBe('stays level');
    expect(contourSummary(DETAIL)).toBe('At the end your pitch rises; the example falls.');
  });

  it('averages pitch per word', () => {
    expect(wordPitch(RESULT.words, 100, DETAIL.learner_f0_hz)).toEqual([185, 225]);
  });
});

describe('layoutAxisLabels (FIX-030)', () => {
  const words = ['Traffic', 'was', 'a', 'lot', 'worse', 'today'];
  // Six segments of unequal length across a 315 px plot (the 390 px phone case).
  const edges = [0, 0.3, 0.4, 0.45, 0.6, 0.8, 1];
  const spans = words.map((_, i) => [edges[i], edges[i + 1]] as [number, number]);

  it('gives every segment a label centred on its middle, inside the plot', () => {
    const out = layoutAxisLabels(words, spans, 315);
    expect(out).toHaveLength(6);
    for (const l of out) {
      expect(l.centre).toBeGreaterThan(0);
      expect(l.centre).toBeLessThan(1);
    }
    expect(out[1].centre).toBeCloseTo(0.35, 1);
  });

  it('puts labels that would touch on different rows, so none overlaps on its row', () => {
    const out = layoutAxisLabels(words, spans, 315);
    const px = (i: number) => out[i].centre * 315;
    const w = (i: number) => Math.max(18, Math.ceil(words[i].length * 7) + 6);
    for (let i = 0; i < words.length; i++)
      for (let j = i + 1; j < words.length; j++)
        if (out[i].row === out[j].row) expect(Math.abs(px(i) - px(j))).toBeGreaterThanOrEqual((w(i) + w(j)) / 2);
    expect(Math.max(...out.map((l) => l.row))).toBeGreaterThan(0);
  });

  it('uses a single row when everything fits', () => {
    const out = layoutAxisLabels(['a', 'b'], [[0, 0.5], [0.5, 1]], 600);
    expect(out.map((l) => l.row)).toEqual([0, 0]);
  });
});
