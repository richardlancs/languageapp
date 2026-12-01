import { act, render, screen, within } from '@testing-library/react';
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
    expect(chips[0]).toHaveTextContent('th said S');
    expect(chips[1]).toHaveTextContent('i clear');
    expect(chips[3]).toHaveTextContent('k not heard');
    expect(chips.map((c) => c.querySelector('svg[data-icon]')?.getAttribute('data-icon'))).toEqual(['cross', 'check', 'check', 'dash']);
    expect(chips[0]).toHaveAccessibleName('th said S. TH: different sound, you said S. Play your TH');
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
    await userEvent.click(screen.getByRole('button', { name: /^i .*IH: clear/ }));
    expect(player.playBlob).toHaveBeenCalledWith(expect.any(Blob), { startMs: 230, endMs: 340 }, 1);
    await userEvent.click(screen.getByRole('button', { name: /Yours, slow/ }));
    expect(player.playBlob).toHaveBeenLastCalledWith(expect.any(Blob), { startMs: 230, endMs: 340 }, 0.75);
  });

  it('explains when the recording is no longer available', async () => {
    setup(null);
    expect(screen.getByRole('button', { name: /^Your take/ })).toBeDisabled();
    expect(screen.getByText(/kept only while this page is open/)).toBeInTheDocument();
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

  it('lists at most two tips, major first, and can show all', async () => {
    setup();
    let items = screen.getAllByRole('listitem').filter((li) => li.dataset.severity);
    expect(items.map((li) => li.dataset.severity)).toEqual(['major', 'minor']);
    await userEvent.click(screen.getByRole('button', { name: 'Show all 3 tips' }));
    items = screen.getAllByRole('listitem').filter((li) => li.dataset.severity);
    expect(items).toHaveLength(3);
  });

  it('"Show me" on a tip selects its word and phone', async () => {
    setup();
    await userEvent.click(screen.getByRole('button', { name: 'Show me in “sink”' }));
    expect(screen.getByRole('button', { name: /^i .*IH: understandable, but not quite the English sound/ })).toHaveAttribute('aria-pressed', 'true');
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

    it('says all clear only for a fully clear take', () => {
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
      expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    });
  });
});
