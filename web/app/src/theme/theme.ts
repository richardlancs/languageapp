import { useSyncExternalStore } from 'react';

/**
 * Colour theme: System (default), Light or Dark.
 *
 * The choice lives in localStorage and on <html data-theme="light|dark"> (no attribute means System,
 * and tokens.css then follows prefers-color-scheme). web/app/index.html runs a small inline copy of
 * `resolveStored` + `applyTheme` before first paint, so the page never flashes the wrong theme; keep
 * the storage key and the colours there in step with this file (theme.test.ts checks both).
 */
export const THEME_KEY = 'clearspeak.theme';
export const THEMES = ['system', 'light', 'dark'] as const;
export type ThemeChoice = (typeof THEMES)[number];

/** Browser chrome colours: --color-primary in light, --color-bg in dark (web/design/tokens.json). */
export const THEME_COLOR = { light: '#2F3BD6', dark: '#0E1022' } as const;

export function isThemeChoice(v: unknown): v is ThemeChoice {
  return v === 'system' || v === 'light' || v === 'dark';
}

/** The saved choice, or 'system' when nothing valid is saved or storage is unavailable. */
export function loadTheme(): ThemeChoice {
  try {
    const v = localStorage.getItem(THEME_KEY);
    return isThemeChoice(v) ? v : 'system';
  } catch {
    return 'system';
  }
}

/** The theme the page is showing now: the explicit choice, else the device setting. */
export function resolveTheme(choice: ThemeChoice, prefersDark: boolean): 'light' | 'dark' {
  return choice === 'system' ? (prefersDark ? 'dark' : 'light') : choice;
}

/** Puts the choice on <html> and keeps the browser's theme-color meta in step. */
export function applyTheme(choice: ThemeChoice, root: HTMLElement = document.documentElement): void {
  if (choice === 'system') root.removeAttribute('data-theme');
  else root.setAttribute('data-theme', choice);
  const prefersDark = typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches;
  const color = THEME_COLOR[resolveTheme(choice, prefersDark)];
  root.ownerDocument.querySelectorAll('meta[name="theme-color"]').forEach((m) => m.setAttribute('content', color));
}

const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

/** Saves and applies a choice. Storage may be blocked; the choice still applies for this visit. */
export function saveTheme(choice: ThemeChoice): void {
  try {
    if (choice === 'system') localStorage.removeItem(THEME_KEY);
    else localStorage.setItem(THEME_KEY, choice);
  } catch {
    // private mode or blocked storage: applied now, not remembered
  }
  current = choice;
  applyTheme(choice);
  emit();
}

let current: ThemeChoice | null = null;
const getSnapshot = (): ThemeChoice => (current ??= loadTheme());
function subscribe(cb: () => void) {
  listeners.add(cb);
  const onStorage = (e: StorageEvent) => {
    if (e.key !== THEME_KEY && e.key !== null) return;
    current = loadTheme();
    applyTheme(current);
    cb();
  };
  addEventListener('storage', onStorage);
  return () => {
    listeners.delete(cb);
    removeEventListener('storage', onStorage);
  };
}

/** The current choice and a setter; another tab's change is picked up too. */
export function useTheme(): [ThemeChoice, (c: ThemeChoice) => void] {
  return [useSyncExternalStore(subscribe, getSnapshot, () => 'system' as const), saveTheme];
}

/** Test hook: forget the cached choice. */
export function resetThemeCache(): void {
  current = null;
}
