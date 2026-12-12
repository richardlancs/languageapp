import { afterEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api/client';
import { analyticsAllowed, track } from './track';

afterEach(() => vi.restoreAllMocks());

describe('track', () => {
  it('sends nothing without analytics consent', () => {
    const post = vi.spyOn(api, 'POST').mockResolvedValue({} as never);
    track({ consents: [] }, 'today_view');
    track({ consents: [{ type: 'analytics', granted: false } as never] }, 'today_view');
    track(null, 'today_view');
    expect(post).not.toHaveBeenCalled();
    expect(analyticsAllowed({ consents: [{ type: 'analytics', granted: true } as never] })).toBe(true);
  });

  it('sends the event with a fresh ID when consented, and swallows failures', () => {
    const post = vi.spyOn(api, 'POST').mockRejectedValue(new Error('offline'));
    track({ consents: [{ type: 'analytics', granted: true } as never] }, 'focus_tile_practice', { skill: 'phone:TH' });
    expect(post).toHaveBeenCalledWith('/v1/events', { body: expect.objectContaining({ name: 'focus_tile_practice', props: { skill: 'phone:TH' } }) });
  });
});
