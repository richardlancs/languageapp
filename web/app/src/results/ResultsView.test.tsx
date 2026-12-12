import { act, render as rtlRender, screen, waitFor, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { MemoryRouter } from 'react-router';

// The results screen links to settings, so it renders inside a router, as in the app.
const render = (ui: ReactElement) => rtlRender(ui, { wrapper: MemoryRouter });
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ALL_NATIVE, RESULT, STRONG_ACCENT, TIPS, withCheck } from '../test/fixtures';
import { ResultsView } from './ResultsView';

function setup(recording: Blob | null = new Blob(['x'], { type: 'audio/webm' })) {
  const player = { playBlob: vi.fn().mockResolvedValue(undefined), playUrl: vi.fn().mockResolvedValue(undefined), stop: vi.fn(), close: vi.fn() };
  const onTryAgain = vi.fn();
  render(
    <ResultsView result={RESULT} feedback={TIPS} recording={recording} item={null} accent="us" onTryAgain={onTryAgain} onNext={vi.fn()} player={player} />,
  );
  return { player, onTryAgain };
}

describe('ResultsView', () => {
  it('flashes sounds that changed since the previous take and says so to screen readers', () => {
    const player = { playBlob: vi.fn().mockResolvedValue(undefined), playUrl: vi.fn().mockResolvedValue(undefined), stop: vi.fn(), close: vi.fn() };
    render(
      <ResultsView
        result={RESULT}
        feedback={TIPS}
        recording={null}
        item={null}
        accent="us"
        onTryAgain={vi.fn()}
        onNext={vi.fn()}
        player={player}
        previous={{ score: 40, verdicts: [['good', 'miss', 'good', 'miss']] }}
      />,
    );
    const chips = within(screen.getByRole('group', { name: 'Sounds in think' })).getAllByRole('button');
    expect(chips.map((c) => c.dataset.changed ?? null)).toEqual(['worse', 'better', null, null]);
    expect(chips[1]).toHaveAccessibleName(/Better than last time$/);
    expect(screen.getByRole('button', { name: /^think/ })).toHaveAttribute('data-changed', 'better');
    expect(screen.getByRole('img', { name: /Overall score/ })).toHaveAccessibleName(`Overall score ${RESULT.overall_0_100} out of 100`);
  });

  it('colours each phone with an icon and a text label, not colour alone', () => {
    setup();
    const group = screen.getByRole('group', { name: 'Sounds in think' });
    const chips = within(group).getAllByRole('button');
    expect(chips.map((c) => c.dataset.verdict)).toEqual(['miss', 'good', 'good', 'missing']);
    expect(chips[0]).toHaveTextContent('th said /s/');
    expect(chips[1]).toHaveTextContent('i clear');
    expect(chips[3]).toHaveTextContent('k not heard');
    expect(chips.map((c) => c.querySelector('svg[data-icon]')?.getAttribute('data-icon'))).toEqual(['cross', 'check', 'check', 'dash']);
    expect(chips[0]).toHaveAccessibleName('th said /s/. /θ/: different sound, you said /s/. Play your /θ/');
    for (const c of chips) expect(c.className).toMatch(/v-(good|miss|missing|close|unsure)/);
  });

  it('shows unsure (no verdict) and close phones in the second word', async () => {
    setup();
    await userEvent.click(screen.getByRole('button', { name: 'sink: almost' }));
    const chips = within(screen.getByRole('group', { name: 'Sounds in sink' })).getAllByRole('button');
    expect(chips.map((c) => c.dataset.verdict)).toEqual(['good', 'close', 'unsure', 'good']);
    expect(chips[2].querySelector('svg[data-icon]')).toHaveAttribute('data-icon', 'question');
    expect(chips[2]).toHaveAccessibleName(/not sure, no verdict/);
  });

  it('words are buttons that expand their sounds', async () => {
    setup();
    const think = screen.getByRole('button', { name: 'think: different sound' });
    expect(think).toHaveAttribute('aria-expanded', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'sink: almost' }));
    expect(think).toHaveAttribute('aria-expanded', 'false');
  });

  it('tapping a phone plays that slice of the learner recording', async () => {
    const { player } = setup();
    await userEvent.click(screen.getByRole('button', { name: /^i .*\/ɪ\/: clear/ }));
    expect(player.playBlob).toHaveBeenCalledWith(expect.any(Blob), { startMs: 230, endMs: 340 }, 1);
    await userEvent.click(screen.getByRole('button', { name: /Yours, slow/ }));
    expect(player.playBlob).toHaveBeenLastCalledWith(expect.any(Blob), { startMs: 230, endMs: 340 }, 0.75);
  });

  it('explains when the recording is no longer available', async () => {
    setup(null);
    expect(screen.getByRole('button', { name: /^Your recording/ })).toBeDisabled();
    expect(screen.getByText(/Recordings are not saved unless you turn that on/)).toBeInTheDocument();
  });

  it('shows the overall score and announces the result in a live region', async () => {
    vi.useFakeTimers();
    setup();
    expect(screen.getByRole('img', { name: 'Overall score 62 out of 100' })).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(screen.getByRole('status')).toHaveTextContent('Results ready. Overall score 62 out of 100.');
    expect(screen.getByRole('heading', { level: 1 })).toHaveFocus();
    vi.useRealTimers();
  });

  it('shows one piece of advice (the top tip) after the measured sounds, and the other tips under Details', async () => {
    setup();
    const advice = screen.getByTestId('advice-text');
    expect(advice).toHaveTextContent('Put the tip of your tongue between your teeth for "th".');
    // The top tip is not repeated anywhere else.
    expect(screen.getAllByText('Put the tip of your tongue between your teeth for "th".')).toHaveLength(1);
    // Measurement first, interpretation after: the word buttons come before the advice in reading order.
    const words = screen.getByRole('group', { name: /words/i });
    expect(words.compareDocumentPosition(advice) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const details = document.querySelector('details') as HTMLElement;
    expect(within(details).queryByText('Put the tip of your tongue between your teeth for "th".')).toBeNull();
    const items = within(details).getAllByRole('listitem').filter((li) => li.dataset.severity);
    expect(items.map((li) => li.dataset.severity)).toEqual(['minor', 'info']);
    expect(details).not.toHaveAttribute('open');
  });

  it('does not repeat tips the coach text already says', async () => {
    const { CoachText } = await import('./CoachText');
    const player = { playBlob: vi.fn(), playUrl: vi.fn(), stop: vi.fn(), close: vi.fn() };
    const text = `${TIPS[1].message} ${TIPS[0].message} ${TIPS[2].message}`;
    render(
      <ResultsView
        result={RESULT}
        feedback={TIPS}
        recording={null}
        item={null}
        accent="us"
        onTryAgain={vi.fn()}
        onNext={vi.fn()}
        player={player}
        coach={<CoachText attemptId="a1" fetch={vi.fn().mockResolvedValue({ attempt_id: 'a1', text, source: 'template' })} pollIntervalMs={1} />}
      />,
    );
    expect(await screen.findByTestId('coach-text')).toHaveTextContent(text);
    // One card with the text; no tips list (all three are in the coach text).
    expect(screen.getAllByText(TIPS[1].message, { exact: false }).filter((el) => !el.classList.contains('visually-hidden'))).toHaveLength(1);
    await waitFor(() => expect(document.querySelector('details')?.querySelector('[data-severity]')).toBeNull());
  });

  it('puts the actions before the word details and the technical panels', () => {
    setup();
    const actions = screen.getByRole('button', { name: 'Try again' });
    const words = screen.getByRole('group', { name: /Words/ });
    expect(actions.compareDocumentPosition(words) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('"Show me" on a tip selects its word and phone', async () => {
    setup();
    await userEvent.click(screen.getByText(/^Details/));
    await userEvent.click(screen.getByRole('button', { name: 'Show me in “sink”' }));
    expect(screen.getByRole('button', { name: /^i .*\/ɪ\/: understandable, but not quite the English sound/ })).toHaveAttribute('aria-pressed', 'true');
  });

  it('record again', async () => {
    const { onTryAgain } = setup();
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(onTryAgain).toHaveBeenCalled();
  });

  describe('Phase 5A', () => {
    const renderResult = (result: typeof RESULT) =>
      render(<ResultsView result={result} feedback={[]} recording={null} item={null} accent="us" onTryAgain={vi.fn()} onNext={vi.fn()} player={{ playBlob: vi.fn(), playUrl: vi.fn(), stop: vi.fn(), close: vi.fn() }} />);

    it('shows a strong accent with a close and a miss, with the long close wording', async () => {
      renderResult(STRONG_ACCENT);
      const chips = within(screen.getByRole('group', { name: 'Sounds in think' })).getAllByRole('button');
      expect(chips.map((c) => c.dataset.verdict)).toEqual(['miss', 'close', 'good', 'missing']);
      await userEvent.click(chips[1]);
      expect(screen.getByText(/understandable, but not quite the English sound/)).toBeInTheDocument();
      expect(chips[1]).toHaveAccessibleName(/understandable, but not quite the English sound/);
      expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Good effort');
    });

    it('says all clear only for a fully clear recording', () => {
      renderResult(ALL_NATIVE);
      expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Every sound was clear');
    });

    it.each([
      ['off_target', /That didn’t sound like the sentence/],
      ['partial', /only heard part of the sentence/],
      ['no_speech', /didn’t hear any speech/],
    ] as const)('shows a retry message for %s, with no score or word chips', (status, re) => {
      renderResult(withCheck(STRONG_ACCENT, status));
      expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent(re);
      expect(screen.queryByRole('img', { name: /Overall score/ })).toBeNull();
      expect(screen.queryByRole('group', { name: /Sounds in/ })).toBeNull();
      expect(screen.queryByRole('group', { name: /Words/i })).toBeNull();
      expect(screen.getByRole('button', { name: 'Record again' })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Next' })).toBeInTheDocument();
    });

    it('a wrong-words result shows the target sentence, what was heard, and a Listen button (FIX-026)', async () => {
      const playUrl = vi.fn().mockResolvedValue(undefined);
      const base = withCheck(STRONG_ACCENT, 'off_target');
      const result = { ...base, utterance_check: { ...base.utterance_check!, recognised_text: 'banana split' } };
      const item = { id: 'i1', text: 'Think about the sink.', reference_audio: [{ accent: 'us', url: 'https://x/ref.mp3' }] } as unknown as Parameters<typeof ResultsView>[0]['item'];
      render(<ResultsView result={result} feedback={[]} recording={null} item={item} accent="us" onTryAgain={vi.fn()} onNext={vi.fn()} player={{ playBlob: vi.fn(), playUrl, stop: vi.fn(), close: vi.fn() }} />);
      expect(screen.getByTestId('retry-target')).toHaveTextContent('Think about the sink.');
      expect(screen.getByText(/We heard/)).toHaveTextContent('banana split');
      await userEvent.click(screen.getByRole('button', { name: /Listen to the example/ }));
      expect(playUrl).toHaveBeenCalledWith('https://x/ref.mp3', 1);
    });
  });
});

describe('ResultsView recording quality', () => {
  const player = { playBlob: vi.fn(), playUrl: vi.fn(), stop: vi.fn(), close: vi.fn() };
  const view = (aq: { snr_db: number; clipped: boolean }) =>
    render(<ResultsView result={{ ...RESULT, audio_quality: { ...RESULT.audio_quality, ...aq } }} feedback={[]} recording={null} item={null} accent="us" onTryAgain={vi.fn()} onNext={vi.fn()} player={player} />);
  it('says a noisy recording may leave sounds unjudged (SNR under 15 dB)', () => {
    view({ snr_db: 9, clipped: false });
    expect(screen.getByTestId('quality-noisy')).toBeInTheDocument();
  });
  it('asks to move the microphone back when the take clipped', () => {
    view({ snr_db: 9, clipped: true });
    expect(screen.getByTestId('quality-clipped')).toBeInTheDocument();
    expect(screen.queryByTestId('quality-noisy')).toBeNull();
  });
  it('says nothing for a clean recording', () => {
    view({ snr_db: 25, clipped: false });
    expect(screen.queryByTestId('quality-noisy')).toBeNull();
    expect(screen.queryByTestId('quality-clipped')).toBeNull();
  });
});
