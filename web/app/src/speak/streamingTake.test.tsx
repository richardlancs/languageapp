import { act, render, renderHook, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { RealtimeSender } from '../attempts/realtime';
import { noSpeechYet, type RecorderState } from '../recorder/recorder';
import { RecordButton } from '../recorder/RecordButton';
import { StreamError } from './StreamError';
import { AudioStream } from './stream';
import { socketFailureCode, useStreamingTake } from './useStreamingTake';

/** A socket that never opens (refused, blocked by a proxy, or 403 on upgrade). */
function blockedSocket() {
  return {
    isOpen: false,
    subscribe: () => () => undefined,
    recent: () => [],
    send: () => null,
    sendBinary: () => false,
    whenOpen: async () => false,
    reconnect: vi.fn<() => void>(),
  } satisfies RealtimeSender;
}

function setOnline(v: boolean) {
  Object.defineProperty(navigator, 'onLine', { value: v, configurable: true });
}

afterEach(() => setOnline(true));

describe('blocked realtime socket (FIX-013)', () => {
  const target = { task: 'open_question' as const, itemId: 'i1', conversationId: null };

  it('reports "live service unavailable", not offline, while the browser is online', async () => {
    const rt = blockedSocket();
    const { result } = renderHook(() => useStreamingTake(() => rt));
    await act(() => result.current.start(target));
    expect(result.current.phase).toEqual({ kind: 'error', code: 'realtime_unavailable', detail: null, failures: 1 });
    expect(result.current.canRetry).toBe(true);
  });

  it('keeps "offline" for a browser that is really offline', async () => {
    setOnline(false);
    expect(socketFailureCode()).toBe('network');
    const { result } = renderHook(() => useStreamingTake(() => blockedSocket()));
    await act(() => result.current.start(target));
    expect(result.current.phase).toMatchObject({ kind: 'error', code: 'network' });
  });

  it('stops offering Try again after the second failure and retries with a fresh connection', async () => {
    const rt = blockedSocket();
    const { result } = renderHook(() => useStreamingTake(() => rt));
    await act(() => result.current.start(target));
    expect(rt.reconnect).not.toHaveBeenCalled();
    await act(() => result.current.start(target));
    expect(rt.reconnect).toHaveBeenCalledTimes(1);
    expect(result.current.phase).toMatchObject({ code: 'realtime_unavailable' });
    expect(result.current.canRetry).toBe(false);
  });

  it('shows a message that is not about the internet connection, with a way back to Speak', () => {
    render(
      <MemoryRouter>
        <StreamError code="realtime_unavailable" detail={null} canRetry={false} onRetry={() => undefined} />
      </MemoryRouter>,
    );
    expect(screen.getByRole('alert').textContent).not.toMatch(/offline|internet connection/i);
    expect(screen.queryByRole('button', { name: /try again/i })).toBeNull();
    expect(screen.getByRole('link', { name: 'Back to Speak' }).getAttribute('href')).toBe('/speak');
  });
});

describe('error frames end the stream at once (FIX-012)', () => {
  it('routes an unprompted audio_silent error (in_reply_to null) to the handler', () => {
    const handlers = new Set<(m: never) => void>();
    const rt = {
      isOpen: true,
      subscribe: (fn: (m: never) => void) => (handlers.add(fn), () => handlers.delete(fn)),
      recent: () => [],
      send: () => 'start-id',
      sendBinary: () => true,
      whenOpen: async () => true,
    } as unknown as RealtimeSender;
    const onError = vi.fn();
    const s = new AudioStream(rt, { task: 'open_question', itemId: 'i', conversationId: null, attemptId: null, codec: 'webm_opus', chunkMs: 250 }, { onError });
    s.start();
    for (const h of handlers) h({ type: 'error', id: 'e1', ts: '', payload: { code: 'audio_silent', detail: 'We could not hear any speech.', in_reply_to: null } } as never);
    expect(onError).toHaveBeenCalledWith('audio_silent', 'We could not hear any speech.');
    // an error that answers some other message is not this stream's
    const s2 = new AudioStream(rt, { task: 'open_question', itemId: 'i', conversationId: null, attemptId: null, codec: 'webm_opus', chunkMs: 250 }, { onError });
    onError.mockClear();
    s2.start();
    for (const h of handlers) h({ type: 'error', id: 'e2', ts: '', payload: { code: 'bad_request', detail: 'x', in_reply_to: 'other-id' } } as never);
    expect(onError).not.toHaveBeenCalled();
  });
});

describe('no-speech hint (FIX-011)', () => {
  const rec = (elapsedMs: number, heardSpeech: boolean): RecorderState => ({ kind: 'recording', startedAt: 0, elapsedMs, level: 0, heardSpeech, lastSpeechAt: null });

  it('appears after 5 s without speech, never once speech was heard, never when not recording', () => {
    expect(noSpeechYet(rec(4_900, false))).toBe(false);
    expect(noSpeechYet(rec(5_000, false))).toBe(true);
    expect(noSpeechYet(rec(20_000, true))).toBe(false);
    expect(noSpeechYet({ kind: 'idle' })).toBe(false);
  });

  it('is shown by the record button while recording continues', () => {
    const { rerender } = render(<RecordButton state={rec(2_000, false)} busy={false} onStart={() => undefined} onStop={() => undefined} />);
    expect(screen.queryByTestId('no-speech-hint')).toBeNull();
    rerender(<RecordButton state={rec(5_500, false)} busy={false} onStart={() => undefined} onStop={() => undefined} />);
    expect(screen.getByTestId('no-speech-hint').textContent).toContain("can't hear you yet");
    expect(screen.getByRole('button', { name: 'Stop recording' })).toBeTruthy();
  });
});
