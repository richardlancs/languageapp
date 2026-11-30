import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { StrictnessPicker } from './StrictnessPicker';
import { loadStrictness, markStrictnessSynced, pendingStrictnessMigration, STRICTNESS_KEY } from './strictness';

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

describe('StrictnessPicker with the profile', () => {
  beforeEach(() => localStorage.clear());

  it('shows the server value and saves a choice through onSave', async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    render(<StrictnessPicker value="intelligible" onSave={onSave} />);
    expect(screen.getByRole('radio', { name: /Understandable/ })).toBeChecked();
    await userEvent.click(screen.getByRole('radio', { name: 'Near-native' }));
    expect(onSave).toHaveBeenCalledWith('near_native');
    expect(screen.getByRole('radio', { name: /Understandable/ })).toBeChecked();
  });

  it('migrates a device value once', () => {
    localStorage.setItem(STRICTNESS_KEY, 'near_native');
    expect(pendingStrictnessMigration('clear')).toBe('near_native');
    expect(pendingStrictnessMigration('near_native')).toBeNull();
    markStrictnessSynced();
    expect(pendingStrictnessMigration('clear')).toBeNull();
  });
});
