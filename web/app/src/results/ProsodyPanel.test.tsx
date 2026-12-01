import { render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { ProsodyDetail, ScoringResult } from '../api/types';
import { ProsodyPanel } from './ProsodyPanel';

const phone = (expected: string, start: number) =>
  ({ expected, recognized: expected, start_ms: start, end_ms: start + 100, gop: 0, score_0_100: 90, error: null, confidence: 0.9, level: null, p_accented: null, p_wrong: null }) as ScoringResult['words'][number]['phones'][number];

const RESULT: ScoringResult = {
  attempt_id: 'a1',
  model_version: 'm',
  audio_quality: { snr_db: 20, clipped: false, too_short: false },
  overall_0_100: 80,
  utterance_check: null,
  strictness: null,
  prosody: { score_0_100: 70, rhythm_npvi: 40, intonation_0_100: 72, lexical_stress_0_100: 100, sentence_stress_0_100: 40, rhythm_0_100: null, reference_npvi: 55 },
  words: [
    { text: 'a', start_ms: 0, end_ms: 100, score_0_100: 90, stress: null, phones: [phone('AH', 0)] },
    {
      text: 'coffee',
      start_ms: 200,
      end_ms: 600,
      score_0_100: 80,
      stress: { expected_syllable: 0, detected_syllable: 0, correct: true, syllable_count: 2, confidence: 0.9 },
      phones: ['K', 'AO', 'F', 'IY'].map((p, i) => phone(p, 200 + i * 100)),
    },
    { text: 'please', start_ms: 700, end_ms: 1000, score_0_100: 90, stress: null, phones: [phone('P', 700), phone('L', 800), phone('IY', 900)] },
  ],
};

const DETAIL: ProsodyDetail = {
  attempt_id: 'a1',
  model_version: 'p',
  frame_ms: 100,
  learner_f0_hz: [180, null, 190, 200, 205, 210, null, 200, 210, 230],
  reference_f0_hz: [185, null, 200, 220, 210, 200, null, 190, 170, 150],
  syllables: [
    { word_index: 1, syllable_index: 0, start_ms: 200, end_ms: 400, expected_stress: 1, prominence: 0.7, detected_primary: true },
    { word_index: 1, syllable_index: 1, start_ms: 400, end_ms: 600, expected_stress: 0, prominence: 0.3, detected_primary: false },
  ],
  nuclear_stress: { expected_word_index: 1, detected_word_index: 2, correct: false },
};

describe('ProsodyPanel', () => {
  it('shows sub-scores, stress dots, sentence stress and the contour with text alternatives', async () => {
    const fetch = vi.fn().mockResolvedValue(DETAIL);
    render(<ProsodyPanel attemptId="a1" result={RESULT} fetch={fetch} />);
    expect(fetch).toHaveBeenCalledWith('a1');

    // Sub-scores that apply (rhythm is null and hidden; word stress is said per word below, not as a number)
    expect(screen.queryByText('Word stress', { selector: 'dt' })).toBeNull();
    expect(screen.queryByText('Rhythm', { selector: 'dt' })).toBeNull();

    // Stress dots: a sentence for screen readers plus a text badge (not colour only)
    const list = await screen.findByRole('list', { name: 'Word stress per word' });
    expect(within(list).getByText(/the stress belongs on the first of 2 syllables\. You stressed it there too\./)).toBeInTheDocument();
    expect(within(list).getByText('Stress in the right place')).toBeInTheDocument();
    expect(within(list).getByText('K AO')).toBeInTheDocument();

    // Sentence stress
    expect(screen.getByRole('heading', { name: 'Sentence stress' })).toBeInTheDocument();
    expect(screen.getByText('The main stress belongs on “coffee”. You stressed “please”.')).toBeInTheDocument();

    // Contour: labelled figure, legend that names the line styles, image summary, table view
    const fig = screen.getByRole('figure', { name: 'Pitch: yours vs. the example' });
    expect(within(fig).getByRole('img')).toHaveAccessibleName('At the end your pitch rises; the example falls.');
    expect(within(fig).getByText('Example (dashed)')).toBeInTheDocument();
    const rows = within(within(fig).getByRole('table')).getAllByRole('row');
    expect(rows).toHaveLength(4);
    expect(rows[2]).toHaveTextContent('coffee');
  });

  it('falls back to WordScore.stress when there is no prosody detail (404)', async () => {
    render(<ProsodyPanel attemptId="a1" result={RESULT} fetch={vi.fn().mockResolvedValue(null)} />);
    const list = await screen.findByRole('list', { name: 'Word stress per word' });
    expect(within(list).getByText('Stress in the right place')).toBeInTheDocument();
    expect(screen.queryByRole('figure')).toBeNull();
  });

  it('renders nothing for a Phase 1 result without prosody', async () => {
    const fetch = vi.fn().mockResolvedValue(null);
    const plain = { ...RESULT, prosody: null, words: [RESULT.words[0]] };
    const { container } = render(<ProsodyPanel attemptId="a1" result={plain} fetch={fetch} />);
    await vi.waitFor(() => expect(fetch).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
  });

  it('never shows an unmeasured score as 0, and explains a real 0', async () => {
    const { visibleSubscores } = await import('./ProsodyPanel');
    const base = { score_0_100: 80, rhythm_npvi: null, reference_npvi: null, intonation_0_100: 72, lexical_stress_0_100: 0, sentence_stress_0_100: null, rhythm_0_100: null } as NonNullable<typeof RESULT.prosody>;
    // Word stress is in the per-word verdicts, so no "0 / 100" next to a good result.
    expect(visibleSubscores(base, true).map((s) => s.key)).toEqual(['intonation_0_100']);
    // Without per-word verdicts a real 0 stays, and the panel explains it.
    expect(visibleSubscores(base, false).map((s) => [s.key, s.value])).toEqual([
      ['lexical_stress_0_100', 0],
      ['intonation_0_100', 72],
    ]);
    // Null and undefined (not measured) are never turned into 0.
    expect(visibleSubscores({ ...base, intonation_0_100: null, lexical_stress_0_100: null }, false)).toEqual([]);
    expect(visibleSubscores(null, false)).toEqual([]);
    render(<ProsodyPanel attemptId="a2" result={{ ...RESULT, words: RESULT.words.map((w) => ({ ...w, stress: null })), prosody: base }} fetch={vi.fn().mockResolvedValue(null)} />);
    expect(await screen.findByText(/0 means this part did not match the example this time/)).toBeInTheDocument();
  });
});
