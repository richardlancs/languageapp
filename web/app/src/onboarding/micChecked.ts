/** Set once the learner has passed the microphone check (onboarding or Account). */
export const MIC_CHECKED_KEY = 'cs.micChecked';

export function micChecked(): boolean {
  try {
    return localStorage.getItem(MIC_CHECKED_KEY) === '1';
  } catch {
    return false;
  }
}
