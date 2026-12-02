import { act, renderHook } from '@testing-library/react';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it } from 'vitest';
import { OnboardingProvider, useOnboarding } from './OnboardingContext';
import { l1Display } from './options';

const wrapper = ({ children }: { children: ReactNode }) => <OnboardingProvider>{children}</OnboardingProvider>;

describe('onboarding answers survive a reload', () => {
  beforeEach(() => sessionStorage.clear());

  it('restores language, goal, accent, consents and the age check, but never the password', () => {
    const first = renderHook(() => useOnboarding(), { wrapper });
    act(() => {
      first.result.current.update({ email: 'a@example.test', l1: 'vi', goal: 'travel', accent: 'uk', adult: true, optional: { audio_storage: true, model_training: false, analytics: false } });
      first.result.current.setPassword('correct horse battery');
    });
    first.unmount();
    expect(sessionStorage.getItem('cs.onboarding')).not.toContain('correct horse');

    const second = renderHook(() => useOnboarding(), { wrapper });
    expect(second.result.current.draft).toMatchObject({ email: 'a@example.test', l1: 'vi', goal: 'travel', accent: 'uk', adult: true });
    expect(second.result.current.draft.optional.audio_storage).toBe(true);
    expect(second.result.current.password).toBe('');
  });
});

describe('l1Display', () => {
  it('shows a language in its own script', () => {
    expect(l1Display('vi')).toBe('Tiếng Việt');
    expect(l1Display('ar')).toBe('العربية');
    expect(l1Display(null)).toBeNull();
  });
});
