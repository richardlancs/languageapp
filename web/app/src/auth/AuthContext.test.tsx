import { render, screen, waitFor } from '@testing-library/react';
import { StrictMode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AuthProvider, useAuth } from './AuthContext';

const get = vi.fn();
vi.mock('../api/client', async (orig) => ({
  ...(await orig<typeof import('../api/client')>()),
  api: { GET: (...a: unknown[]) => get(...a), PATCH: vi.fn() },
}));

function Who() {
  const { me } = useAuth();
  return <p>{me === undefined ? 'loading' : me ? `hi ${me.id}` : 'guest'}</p>;
}
const setup = () =>
  render(
    <StrictMode>
      <AuthProvider>
        <Who />
      </AuthProvider>
    </StrictMode>,
  );

beforeEach(() => {
  get.mockReset();
  document.cookie = 'cs_csrf=; path=/; max-age=0';
});

describe('AuthProvider first load', () => {
  it('does not call /v1/me when there is no session cookie', () => {
    setup();
    expect(screen.getByText('guest')).toBeInTheDocument();
    expect(get).not.toHaveBeenCalled();
  });

  it('calls /v1/me once, even under StrictMode, when a session may exist', async () => {
    document.cookie = 'cs_csrf=abc; path=/';
    get.mockResolvedValue({ data: { id: 'u1', time_zone: 'UTC' }, response: new Response(null, { status: 200 }) });
    setup();
    await waitFor(() => expect(screen.getByText('hi u1')).toBeInTheDocument());
    expect(get).toHaveBeenCalledTimes(1);
  });

  it('is a guest when the session has expired (401)', async () => {
    document.cookie = 'cs_csrf=abc; path=/';
    get.mockResolvedValue({ error: { code: 'unauthenticated', status: 401, errors: [] }, response: new Response(null, { status: 401 }) });
    setup();
    await waitFor(() => expect(screen.getByText('guest')).toBeInTheDocument());
    expect(get).toHaveBeenCalledTimes(1);
  });
});
