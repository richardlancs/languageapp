import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { StrictnessPicker } from './StrictnessPicker';
import { loadStrictness, STRICTNESS_KEY } from './strictness';

describe('StrictnessPicker', () => {
  beforeEach(() => localStorage.clear());

  it('defaults to clear, explains each level and remembers the choice on this device', async () => {
    render(<StrictnessPicker />);
    expect(screen.getByRole('radio', { name: /Clear/ })).toBeChecked();
    expect(screen.getByRole('radio', { name: 'Near-native' })).toHaveAccessibleDescription(/Strictest/);
    await userEvent.click(screen.getByRole('radio', { name: 'Near-native' }));
    expect(localStorage.getItem(STRICTNESS_KEY)).toBe('near_native');
    expect(loadStrictness()).toBe('near_native');
  });

  it('ignores a bad stored value', () => {
    localStorage.setItem(STRICTNESS_KEY, 'bogus');
    expect(loadStrictness()).toBe('clear');
  });
});
