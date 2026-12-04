import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { applyTheme, isThemeChoice, loadTheme, resetThemeCache, resolveTheme, saveTheme, THEME_COLOR, THEME_KEY } from './theme';

const meta = () => document.querySelector('meta[name="theme-color"]')!.getAttribute('content');

beforeEach(() => {
  localStorage.clear();
  resetThemeCache();
  document.documentElement.removeAttribute('data-theme');
  document.head.innerHTML = '<meta name="theme-color" content="#2F3BD6">';
  vi.stubGlobal('matchMedia', (q: string) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} }));
});
afterEach(() => vi.unstubAllGlobals());

describe('theme choice', () => {
  it('defaults to system and ignores junk in storage', () => {
    expect(loadTheme()).toBe('system');
    localStorage.setItem(THEME_KEY, 'purple');
    expect(loadTheme()).toBe('system');
    expect(isThemeChoice('dark')).toBe(true);
    expect(isThemeChoice(undefined)).toBe(false);
  });

  it('resolves system from the device setting', () => {
    expect(resolveTheme('system', true)).toBe('dark');
    expect(resolveTheme('system', false)).toBe('light');
    expect(resolveTheme('light', true)).toBe('light');
    expect(resolveTheme('dark', false)).toBe('dark');
  });

  it('dark and light set data-theme and the browser colour; system removes the attribute', () => {
    saveTheme('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(localStorage.getItem(THEME_KEY)).toBe('dark');
    expect(meta()).toBe(THEME_COLOR.dark);
    saveTheme('light');
    expect(document.documentElement.dataset.theme).toBe('light');
    expect(meta()).toBe(THEME_COLOR.light);
    saveTheme('system');
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
    expect(localStorage.getItem(THEME_KEY)).toBeNull();
    expect(loadTheme()).toBe('system');
  });

  it('system follows prefers-color-scheme for the browser colour', () => {
    vi.stubGlobal('matchMedia', (q: string) => ({ matches: true, media: q }));
    applyTheme('system');
    expect(meta()).toBe(THEME_COLOR.dark);
  });

  it('still applies when storage throws', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(loadTheme()).toBe('system');
    saveTheme('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
    vi.restoreAllMocks();
  });
});

describe('pre-paint script (public/theme-init.js)', () => {
  const html = readFileSync(join(__dirname, '../../index.html'), 'utf8');
  const script = readFileSync(join(__dirname, '../../public/theme-init.js'), 'utf8');
  const tag = '<script src="/theme-init.js"></script>';

  it('reads the same storage key and uses the same browser colours as theme.ts', () => {
    expect(script).toContain(`'${THEME_KEY}'`);
    expect(script).toContain(THEME_COLOR.dark);
    expect(script).toContain(THEME_COLOR.light);
  });

  it('runs before the stylesheet module and sets data-theme', () => {
    // A classic (blocking) script in <head>, after the theme-color meta it updates and before the
    // app module. No inline script: the production CSP is script-src 'self'.
    expect(html).not.toMatch(/<script>/);
    expect(html.indexOf(tag)).toBeGreaterThan(html.indexOf('name="theme-color"'));
    expect(html.indexOf(tag)).toBeLessThan(html.indexOf('type="module"'));
    document.head.innerHTML = '<meta name="theme-color" content="#2F3BD6">';
    localStorage.setItem(THEME_KEY, 'dark');
    new Function(script)();
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(meta()).toBe(THEME_COLOR.dark);
    // nothing saved: no attribute, so tokens.css follows the device
    document.documentElement.removeAttribute('data-theme');
    localStorage.clear();
    new Function(script)();
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
  });
});
