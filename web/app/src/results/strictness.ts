import type { components } from '../api/schema';

export type Strictness = components['schemas']['Strictness'];
export const STRICTNESS_LEVELS: Strictness[] = ['intelligible', 'clear', 'near_native'];
export const DEFAULT_STRICTNESS: Strictness = 'clear';
export const STRICTNESS_KEY = 'clearspeak.strictness';

export const STRICTNESS_SYNCED_KEY = 'clearspeak.strictness.synced';

export function isStrictness(v: unknown): v is Strictness {
  return STRICTNESS_LEVELS.some((s) => s === v);
}

/**
 * The strictness kept on this device. The server profile (`scoring_strictness`) is the source of truth;
 * this copy is only the offline fallback and the value migrated once to the server.
 */
export function loadStrictness(): Strictness {
  try {
    const v = localStorage.getItem(STRICTNESS_KEY);
    return STRICTNESS_LEVELS.find((s) => s === v) ?? DEFAULT_STRICTNESS;
  } catch {
    return DEFAULT_STRICTNESS;
  }
}

export function saveStrictness(s: Strictness): void {
  try {
    localStorage.setItem(STRICTNESS_KEY, s);
  } catch {
    // private mode: the choice lasts until the page closes
  }
}

/**
 * A value saved on this device before strictness lived in the profile, to send to the server once:
 * returns it when it is valid, differs from the server's and has not been migrated yet.
 */
export function pendingStrictnessMigration(server: Strictness): Strictness | null {
  try {
    if (localStorage.getItem(STRICTNESS_SYNCED_KEY)) return null;
    const v = localStorage.getItem(STRICTNESS_KEY);
    return isStrictness(v) && v !== server ? v : null;
  } catch {
    return null;
  }
}

export function markStrictnessSynced(): void {
  try {
    localStorage.setItem(STRICTNESS_SYNCED_KEY, '1');
  } catch {
    // nothing to remember it in; the worst case is one repeated, harmless PATCH
  }
}
