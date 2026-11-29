import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import { OnboardingProvider } from '../onboarding/OnboardingContext';
import { SignUp } from './SignUp';

vi.mock('./GoogleButton', () => ({ GoogleButton: () => null }));

function setup() {
  render(
    <MemoryRouter>
      <OnboardingProvider>
        <SignUp />
      </OnboardingProvider>
    </MemoryRouter>,
  );
}

describe('SignUp inline validation (reward early, punish late)', () => {
  it('shows no error while typing, an error after leaving the field, and clears it once fixed', async () => {
    setup();
    const email = screen.getByLabelText('Email');
    await userEvent.type(email, 'ann@exa');
    expect(screen.queryByText(/Enter an email address/)).toBeNull();
    await userEvent.tab();
    expect(screen.getByText(/Enter an email address/)).toBeInTheDocument();
    await userEvent.type(email, 'mple.com');
    expect(screen.queryByText(/Enter an email address/)).toBeNull();
    expect(email.closest('.field')?.querySelector('.field-ok')).not.toBeNull();
  });

  it('password: no error mid-word; the length ring closes at 12 characters', async () => {
    setup();
    const pw = screen.getByLabelText('Password');
    await userEvent.type(pw, 'short');
    expect(screen.queryByText(/Use at least 12 characters/)).toBeNull();
    await userEvent.type(pw, '-but-longer');
    expect(document.querySelector('.length-ring')).toHaveAttribute('data-complete', 'true');
  });
});
