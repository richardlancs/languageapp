import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { Account } from './Account';

const updateMe = vi.fn();
const logout = vi.fn();

const ME = {
  id: 'u1',
  email: 'learner@example.test',
  l1: 'vi',
  target_accent: 'us',
  plan_id: 'free',
  scoring_strictness: null,
  consents: [
    { type: 'terms_of_service', granted: true },
    { type: 'privacy_policy', granted: true },
    { type: 'audio_processing', granted: true },
  ],
};

vi.mock('./AuthContext', () => ({
  useAuth: () => ({ me: ME, updateMe, logout }),
}));
// The settings widgets have their own tests; this file covers the Account page's own markup.
vi.mock('../reminders/ReminderSettings', () => ({ ReminderSettings: () => null }));
vi.mock('../results/StrictnessPicker', () => ({ StrictnessPicker: () => null }));
vi.mock('../i18n/LocaleSwitcher', () => ({ LocaleSwitcher: () => null }));
vi.mock('../theme/ThemePicker', () => ({ ThemePicker: () => null }));

beforeEach(() => {
  vi.resetAllMocks();
  updateMe.mockResolvedValue(ME);
  logout.mockResolvedValue(undefined);
});

function page() {
  render(
    <MemoryRouter initialEntries={['/account']}>
      <Routes>
        <Route path="/account" element={<Account />} />
        <Route path="/welcome" element={<h1>Welcome page</h1>} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('Account page', () => {
  it('groups every consent switch in one labelled list, with ToS and privacy locked', () => {
    page();
    const group = screen.getByRole('group', { name: 'Your choices' });
    const switches = within(group).getAllByRole('switch');
    expect(switches).toHaveLength(6);
    const locked = switches.filter((s) => s.getAttribute('aria-disabled') === 'true');
    expect(locked).toHaveLength(2);
    expect(within(group).getAllByText('Required')).toHaveLength(2);
  });

  it('lists plan, reports and data pages as navigation rows with descriptions', () => {
    page();
    const nav = screen.getByRole('navigation', { name: 'Plan, reports and privacy' });
    const expected: [string, string, string][] = [
      ['Practice offline', '/offline', 'Drills saved on this device, for when you have no connection.'],
      ['Plan and billing', '/account/billing', 'Your current plan, payments and renewal.'],
      ['Compare plans', '/pricing', 'See what each plan includes.'],
      ['Weekly reports and goals', '/reports', 'Your weekly summary and practice goal.'],
      ['Your data: export or delete', '/account/privacy', 'Download a copy of your data or delete your account.'],
    ];
    const links = within(nav).getAllByRole('link');
    expect(links).toHaveLength(expected.length);
    expected.forEach(([name, href, desc], i) => {
      expect(links[i]).toHaveAccessibleName(name);
      expect(links[i]).toHaveAccessibleDescription(desc);
      expect(links[i]).toHaveAttribute('href', href);
    });
  });

  it('places the links after the choices and before the actions', () => {
    page();
    const choices = screen.getByRole('group', { name: 'Your choices' });
    const nav = screen.getByRole('navigation', { name: 'Plan, reports and privacy' });
    const logOut = screen.getByRole('button', { name: 'Log out' });
    expect(choices.compareDocumentPosition(nav) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(nav.compareDocumentPosition(logOut) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('logs out and goes to the welcome page', async () => {
    page();
    await userEvent.click(screen.getByRole('button', { name: 'Log out' }));
    await waitFor(() => expect(logout).toHaveBeenCalled());
    expect(await screen.findByRole('heading', { name: 'Welcome page' })).toBeInTheDocument();
  });
});
