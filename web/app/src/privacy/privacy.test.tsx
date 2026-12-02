import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Me } from '../api/types';
import { Legal } from '../components/Legal';
import { DeletionPending } from './DeletionPending';
import { PrivacyPage } from './PrivacyPage';

const get = vi.fn();
const post = vi.fn();
const refresh = vi.fn();
const logout = vi.fn();
let signedIn: boolean;

vi.mock('../api/client', async (orig) => ({
  ...(await orig<typeof import('../api/client')>()),
  api: { GET: (...a: unknown[]) => get(...a), POST: (...a: unknown[]) => post(...a) },
}));
vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ me: signedIn ? { id: 'u1' } : null, refresh, logout }),
}));

const ok = (data: unknown) => Promise.resolve({ data, response: { ok: true, status: 200, headers: new Headers() } });
const problem = (status: number, code: string, detail = '') =>
  Promise.resolve({
    error: { type: 'x', title: code, status, code, detail, errors: [] },
    response: { ok: false, status, headers: new Headers() },
  });

const DELETE_JOB = {
  id: 'job-1',
  kind: 'delete',
  status: 'scheduled',
  requested_at: '2026-12-01T10:00:00Z',
  scheduled_for: '2026-12-08T10:00:00Z',
  completed_at: null,
  expires_at: null,
  size_bytes: null,
};

beforeEach(() => {
  vi.resetAllMocks();
  signedIn = true;
  refresh.mockResolvedValue(null);
  logout.mockResolvedValue(undefined);
  get.mockImplementation(() => ok({ jobs: [] }));
});

function page() {
  render(
    <MemoryRouter>
      <PrivacyPage />
    </MemoryRouter>,
  );
}

describe('data export (FIX-001)', () => {
  it('sends the password with the export request', async () => {
    post.mockImplementation(() => ok({ ...DELETE_JOB, id: 'e1', kind: 'export', status: 'queued', scheduled_for: null }));
    page();
    await userEvent.type(screen.getByLabelText('Password to confirm'), 'correct-horse');
    await userEvent.click(screen.getByRole('button', { name: 'Request my data' }));
    await waitFor(() => expect(post).toHaveBeenCalled());
    expect(post.mock.calls[0][0]).toBe('/v1/me/dsar');
    expect(post.mock.calls[0][1].body).toEqual({ kind: 'export', password: 'correct-horse' });
    expect(await screen.findByText('Data export', { selector: 'strong' })).toBeInTheDocument();
  });

  it('shows a wrong password next to the button, with no Log in link', async () => {
    post.mockImplementation(() => problem(403, 'reauth_required', 'The password is not correct.'));
    page();
    await userEvent.type(screen.getByLabelText('Password to confirm'), 'nope');
    await userEvent.click(screen.getByRole('button', { name: 'Request my data' }));
    const form = screen.getByLabelText('Password to confirm').closest('form')!;
    expect(await within(form).findByText('That password is not correct. Try again.')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Log in' })).toBeNull();
  });

  it('asks for the password, or a fresh sign-in, when none was sent', async () => {
    post.mockImplementation(() => problem(403, 'reauth_required', 'Enter your password to continue.'));
    page();
    await userEvent.click(screen.getByRole('button', { name: 'Request my data' }));
    const form = screen.getByLabelText('Password to confirm').closest('form')!;
    expect(await within(form).findByText(/Enter your password to continue/)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Log in' })).toBeNull();
    await userEvent.click(within(form).getByRole('button', { name: 'Log out' }));
    expect(logout).toHaveBeenCalled();
  });

  it('keeps Delete my account disabled until the confirmation is ticked', async () => {
    page();
    const del = screen.getByRole('heading', { name: 'Delete your account' }).nextElementSibling as HTMLElement;
    const button = within(del).getByRole('button', { name: 'Delete my account' });
    expect(button).toBeDisabled();
    await userEvent.click(within(del).getByRole('checkbox'));
    expect(button).toBeEnabled();
    await userEvent.click(within(del).getByRole('checkbox'));
    expect(button).toBeDisabled();
  });

  it('shows a wrong delete password next to the delete button', async () => {
    post.mockImplementation(() => problem(403, 'reauth_required'));
    page();
    const del = screen.getByRole('heading', { name: 'Delete your account' }).nextElementSibling as HTMLElement;
    await userEvent.type(within(del).getByLabelText('Password'), 'nope');
    await userEvent.click(within(del).getByRole('checkbox'));
    await userEvent.click(within(del).getByRole('button', { name: 'Delete my account' }));
    expect(await within(del).findByText('That password is not correct. Try again.')).toBeInTheDocument();
  });
});

describe('deletion pending screen (FIX-002)', () => {
  const me = { id: 'u1', deletion_scheduled_for: '2026-12-08T10:00:00Z' } as Me;

  it('shows the date, and cancelling refreshes the account', async () => {
    get.mockImplementation(() => ok({ jobs: [DELETE_JOB] }));
    post.mockImplementation(() => ok({ ...DELETE_JOB, status: 'cancelled' }));
    render(<DeletionPending me={me} />);
    expect(screen.getByRole('heading', { level: 1, name: 'Your account is scheduled for deletion' })).toBeInTheDocument();
    expect(screen.getByText(/deleted for good on/)).toBeInTheDocument();
    const cancel = screen.getByRole('button', { name: 'Cancel deletion' });
    await waitFor(() => expect(cancel).toBeEnabled());
    await userEvent.click(cancel);
    await waitFor(() => expect(refresh).toHaveBeenCalled());
    expect(post.mock.calls[0][0]).toBe('/v1/me/dsar/{job_id}/cancel');
    expect(post.mock.calls[0][1].params.path.job_id).toBe('job-1');
  });

  it('offers log out and nothing else of the app', async () => {
    get.mockImplementation(() => ok({ jobs: [DELETE_JOB] }));
    render(<DeletionPending me={me} />);
    await userEvent.click(screen.getByRole('button', { name: 'Log out' }));
    expect(logout).toHaveBeenCalled();
    expect(screen.queryByRole('navigation')).toBeNull();
  });
});

describe('legal pages (FIX-003)', () => {
  it('says it is a draft and links to Your data when signed in', () => {
    render(
      <MemoryRouter initialEntries={['/legal/privacy']}>
        <Routes>
          <Route path="legal/:doc" element={<Legal />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(screen.getByRole('note')).toHaveTextContent(/draft/i);
    expect(screen.getByRole('link', { name: 'Account, Your data' })).toHaveAttribute('href', '/account/privacy');
  });

  it('does not link a guest to a page they cannot open', () => {
    signedIn = false;
    render(
      <MemoryRouter initialEntries={['/legal/privacy']}>
        <Routes>
          <Route path="legal/:doc" element={<Legal />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(screen.queryByRole('link', { name: 'Account, Your data' })).toBeNull();
    expect(screen.getByText(/After you sign in/)).toBeInTheDocument();
  });

  it('shows not found for an unknown legal page instead of the Terms', () => {
    render(
      <MemoryRouter initialEntries={['/legal/foo']}>
        <Routes>
          <Route path="legal/:doc" element={<Legal />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { level: 1, name: 'Page not found' })).toBeInTheDocument();
    expect(screen.queryByRole('note')).toBeNull();
  });
});
