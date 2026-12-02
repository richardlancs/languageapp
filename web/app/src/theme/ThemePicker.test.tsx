import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { THEME_KEY, resetThemeCache } from './theme';
import { ThemePicker } from './ThemePicker';

beforeEach(() => {
  localStorage.clear();
  resetThemeCache();
  document.documentElement.removeAttribute('data-theme');
});

describe('ThemePicker', () => {
  it('offers System, Light and Dark with System selected by default', () => {
    render(<ThemePicker />);
    expect(screen.getAllByRole('radio')).toHaveLength(3);
    expect(screen.getByRole('radio', { name: 'Same as my device' })).toBeChecked();
  });

  it('choosing Dark applies and saves it; choosing System clears it', async () => {
    const user = userEvent.setup();
    render(<ThemePicker />);
    await user.click(screen.getByRole('radio', { name: 'Dark' }));
    expect(screen.getByRole('radio', { name: 'Dark' })).toBeChecked();
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(localStorage.getItem(THEME_KEY)).toBe('dark');
    await user.click(screen.getByRole('radio', { name: 'Same as my device' }));
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
    expect(localStorage.getItem(THEME_KEY)).toBeNull();
  });
});
