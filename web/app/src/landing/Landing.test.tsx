import { render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';
import { AuthProvider } from '../auth/AuthContext';
import { Landing } from './Landing';

function setup() {
  render(
    <MemoryRouter initialEntries={['/welcome']}>
      <AuthProvider>
        <Landing />
      </AuthProvider>
    </MemoryRouter>,
  );
}

describe('Landing', () => {
  it('has one h1 and an h2 per section', () => {
    setup();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    expect(screen.getAllByRole('heading', { level: 2 }).length).toBeGreaterThanOrEqual(3);
  });

  it('links to sign up and log in', () => {
    setup();
    const main = within(screen.getByRole('main'));
    const signups = main.getAllByRole('link', { name: 'Start free' });
    expect(signups.length).toBeGreaterThanOrEqual(1);
    for (const a of signups) expect(a).toHaveAttribute('href', '/signup');
    const logins = screen.getAllByRole('link', { name: 'Log in' });
    expect(logins.length).toBeGreaterThanOrEqual(1);
    for (const a of logins) expect(a).toHaveAttribute('href', '/login');
  });

  it('states what happens to voice recordings and links to the privacy page', () => {
    setup();
    const main = within(screen.getByRole('main'));
    expect(main.getByText(/then delete it unless you choose to keep it/)).toBeInTheDocument();
    expect(main.getByRole('link', { name: 'Privacy and your data' })).toHaveAttribute('href', '/legal/privacy');
  });

  it('shows how it works as an ordered list of three steps', () => {
    setup();
    const section = screen.getByRole('heading', { level: 2, name: 'How it works' }).closest('section')!;
    const list = within(section).getByRole('list');
    expect(list.tagName).toBe('OL');
    expect(within(list).getAllByRole('listitem')).toHaveLength(3);
  });

  it('has the landmarks, a skip link and the footer links', () => {
    setup();
    expect(screen.getByRole('banner')).toBeInTheDocument();
    expect(screen.getByRole('main')).toHaveAttribute('id', 'main');
    expect(screen.getByRole('link', { name: 'Skip to content' })).toHaveAttribute('href', '#main');
    const footer = within(screen.getByRole('contentinfo'));
    expect(footer.getByRole('link', { name: 'Privacy policy' })).toHaveAttribute('href', '/legal/privacy');
    expect(footer.getByRole('link', { name: 'Terms of service' })).toHaveAttribute('href', '/legal/terms');
    expect(footer.getByRole('link', { name: 'Plans and pricing' })).toHaveAttribute('href', '/pricing');
    expect(footer.getByRole('link', { name: 'Practice offline' })).toHaveAttribute('href', '/offline');
  });
});
