import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useRetryWhenOnline } from './useRetryWhenOnline';

describe('useRetryWhenOnline', () => {
  it('retries once when the online event fires while waiting', () => {
    const retry = vi.fn();
    renderHook(() => useRetryWhenOnline(true, retry));
    act(() => void window.dispatchEvent(new Event('online')));
    act(() => void window.dispatchEvent(new Event('online')));
    expect(retry).toHaveBeenCalledTimes(1);
  });
  it('does nothing when not waiting, and stops listening when it unmounts', () => {
    const retry = vi.fn();
    const idle = renderHook(() => useRetryWhenOnline(false, retry));
    act(() => void window.dispatchEvent(new Event('online')));
    idle.unmount();
    const live = renderHook(() => useRetryWhenOnline(true, retry));
    live.unmount();
    act(() => void window.dispatchEvent(new Event('online')));
    expect(retry).not.toHaveBeenCalled();
  });
  it('calls the latest retry function', () => {
    const first = vi.fn();
    const second = vi.fn();
    const { rerender } = renderHook(({ fn }) => useRetryWhenOnline(true, fn), { initialProps: { fn: first } });
    rerender({ fn: second });
    act(() => void window.dispatchEvent(new Event('online')));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledTimes(1);
  });
});
