import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';
import { t } from '../i18n/i18n';
import { PlacementResultView } from './Placement';

describe('placement copy', () => {
  it('the counter reads "3 of up to 20"', () => {
    expect(t('placement.progress.count', { n: 3, max: 20 })).toBe('3 of up to 20');
  });

  it('the end screen explains the level and offers a clear next step', () => {
    render(
      <MemoryRouter>
        <PlacementResultView result={{ focus_skills: ['phone:R@onset'], level_estimate: 'B1', items_answered: 12, converged: true }} onStart={() => undefined} starting={false} />
      </MemoryRouter>,
    );
    expect(screen.getByText(/A1 is beginner, C2 is advanced/)).toBeInTheDocument();
    expect(screen.getByText(/from 12 short recordings/)).toBeInTheDocument();
    expect(document.querySelectorAll('.btn.primary')).toHaveLength(1);
    expect(screen.getByRole('link', { name: 'Go to Today' })).toHaveAttribute('href', '/today');
  });
});
