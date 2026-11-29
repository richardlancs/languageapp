import type { components } from '../api/schema';

export type Strictness = components['schemas']['Strictness'];
export const STRICTNESS_LEVELS: Strictness[] = ['intelligible', 'clear', 'near_native'];
export const DEFAULT_STRICTNESS: Strictness = 'clear';
export const STRICTNESS_KEY = 'clearspeak.strictness';

/**
 * The learner's chosen strictness, kept on this device.
 * TODO(lead): send this as `ScoreRequest.strictness` once the API client forwards it (the types already have the field).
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
