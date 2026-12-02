import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { WsServerMessage } from '../api/types';
import type { RealtimeLike } from '../attempts/realtime';
import { AdviceContext } from './advice';
import { CoachText, joinDeltas } from './CoachText';

class FakeRealtime implements RealtimeLike {
  isOpen = true;
  handlers = new Set<(m: WsServerMessage) => void>();
  buffer: WsServerMessage[] = [];
  subscribe(fn: (m: WsServerMessage) => void) {
    this.handlers.add(fn);
    return () => this.handlers.delete(fn);
  }
  recent() {
    return this.buffer;
  }
  emit(m: WsServerMessage) {
    act(() => this.handlers.forEach((h) => h(m)));
  }
}
const env = { id: 'x', ts: '2026-11-27T10:00:00Z' };
const delta = (seq: number, text_delta: string, attempt_id = 'a1'): WsServerMessage => ({ ...env, type: 'coach.delta', payload: { attempt_id, seq, text_delta, done: false } });

afterEach(() => vi.useRealTimers());

describe('CoachText', () => {
  it('joins deltas in seq order', () => {
    expect(joinDeltas(new Map([[1, 'b'], [0, 'a ']]))).toBe('a b');
  });

  it('streams coach.delta, ignores other attempts, and announces only the final coach.done text', () => {
    const rt = new FakeRealtime();
    rt.buffer.push(delta(0, 'Nice vowel. '));
    const fetch = vi.fn().mockResolvedValue(null);
    render(<CoachText attemptId="a1" realtime={() => rt} fetch={fetch} />);
    expect(screen.getByTestId('coach-text')).toHaveTextContent('Nice vowel.');
    rt.emit(delta(2, 'teeth.'));
    rt.emit(delta(1, 'Tongue between ', 'a1'));
    rt.emit(delta(1, 'IGNORED ', 'other'));
    expect(screen.getByTestId('coach-text')).toHaveTextContent('Nice vowel. Tongue between teeth.');
    expect(screen.getByRole('status')).toHaveTextContent('');
    expect(screen.getByRole('region', { name: /Coach/ })).toHaveAttribute('aria-busy', 'true');

    rt.emit({ ...env, type: 'coach.done', payload: { attempt_id: 'a1', text: 'Nice vowel. Rest your tongue between your teeth.', source: 'llm' } });
    expect(screen.getByTestId('coach-text')).toHaveTextContent('Nice vowel. Rest your tongue between your teeth.');
    expect(screen.getByRole('status')).toHaveTextContent('Coach: Nice vowel. Rest your tongue between your teeth.');
    expect(screen.getByRole('region', { name: /Coach/ })).toHaveAttribute('aria-busy', 'false');
    expect(fetch).not.toHaveBeenCalled();
  });

  it('fetches GET /coach without a socket, retrying while it is 404', async () => {
    vi.useFakeTimers();
    const fetch = vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce({ attempt_id: 'a1', text: 'Good rhythm.', source: 'template' });
    render(<CoachText attemptId="a1" fetch={fetch} pollIntervalMs={100} />);
    expect(screen.getByText('Your coach is writing a note…')).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(0));
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(screen.getByTestId('coach-text')).toHaveTextContent('Good rhythm.');
  });

  it('disappears when the coach is off (never arrives)', async () => {
    vi.useFakeTimers();
    const fetch = vi.fn().mockResolvedValue(null);
    const { container } = render(<CoachText attemptId="a1" fetch={fetch} pollIntervalMs={10} maxPolls={3} />);
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(fetch).toHaveBeenCalledTimes(3);
    expect(container).toBeEmptyDOMElement();
  });

  it('drops the typing caret when the stream goes quiet without coach.done', () => {
    vi.useFakeTimers();
    const rt = new FakeRealtime();
    const fetch = vi.fn().mockResolvedValue(null);
    const { container } = render(<CoachText attemptId="a1" realtime={() => rt} fetch={fetch} pollDelayMs={60_000} />);
    rt.emit(delta(0, 'Close! Your L was nearly there.'));
    expect(container.querySelector('.coach-caret')).not.toBeNull();
    act(() => vi.advanceTimersByTime(2600));
    expect(container.querySelector('.coach-caret')).toBeNull();
    expect(screen.getByRole('region', { name: /Coach/ })).toHaveAttribute('data-state', 'done');
  });

  it('shows the top tip while the coach writes and when it never arrives, then the coach text instead of it', async () => {
    vi.useFakeTimers();
    const report = vi.fn();
    const fetch = vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce({ attempt_id: 'a1', text: 'Coach note.', source: 'llm' });
    render(
      <AdviceContext.Provider value={{ tip: 'Template tip.', report }}>
        <CoachText attemptId="a1" fetch={fetch} pollIntervalMs={100} />
      </AdviceContext.Provider>,
    );
    expect(screen.getByTestId('coach-text')).toHaveTextContent('Template tip.');
    await act(() => vi.advanceTimersByTimeAsync(0));
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(screen.getByTestId('coach-text')).toHaveTextContent('Coach note.');
    expect(screen.queryByText('Template tip.')).toBeNull();
    expect(report).toHaveBeenLastCalledWith('Coach note.');
  });

  it('keeps the top tip when the coach is off', async () => {
    vi.useFakeTimers();
    const fetch = vi.fn().mockResolvedValue(null);
    render(
      <AdviceContext.Provider value={{ tip: 'Template tip.', report: vi.fn() }}>
        <CoachText attemptId="a1" fetch={fetch} pollIntervalMs={10} maxPolls={2} />
      </AdviceContext.Provider>,
    );
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(screen.getByTestId('coach-text')).toHaveTextContent('Template tip.');
  });
});
