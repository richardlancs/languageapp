import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react';
import type { Accent } from '../api/types';
import type { Goal, OptionalConsent } from './options';

/**
 * Sign-up details collected before POST /v1/auth/register (which needs L1 and consents).
 * Everything here is kept in sessionStorage so a reload keeps the answers; the password is not.
 */
export interface OnboardingDraft {
  email: string;
  displayName: string;
  l1: string | null;
  goal: Goal | null;
  accent: Accent;
  optional: Record<OptionalConsent, boolean>;
  /** The "I am 18 or older" check on the consent step. */
  adult: boolean;
  /** Step to return to after the learner re-enters their password (the password is never stored). */
  resume: string | null;
}

const KEY = 'cs.onboarding';
const EMPTY: OnboardingDraft = {
  email: '',
  displayName: '',
  l1: null,
  goal: null,
  accent: 'us',
  optional: { audio_storage: false, model_training: false, analytics: false },
  adult: false,
  resume: null,
};

function load(): OnboardingDraft {
  try {
    const raw = sessionStorage.getItem(KEY);
    return raw ? { ...EMPTY, ...(JSON.parse(raw) as Partial<OnboardingDraft>) } : EMPTY;
  } catch {
    return EMPTY;
  }
}

interface Value {
  draft: OnboardingDraft;
  update: (p: Partial<OnboardingDraft>) => void;
  /** Held in memory only, never written to storage. */
  password: string;
  setPassword: (p: string) => void;
  clear: () => void;
  /** True while the consent step creates the account, so route guards do not redirect mid-flow. */
  finishing: boolean;
  setFinishing: (v: boolean) => void;
}

const Ctx = createContext<Value | null>(null);

export function OnboardingProvider({ children }: { children: ReactNode }) {
  const [draft, setDraft] = useState<OnboardingDraft>(load);
  const [password, setPassword] = useState('');
  const [finishing, setFinishing] = useState(false);

  const update = useCallback((p: Partial<OnboardingDraft>) => {
    setDraft((d) => {
      const next = { ...d, ...p };
      try {
        sessionStorage.setItem(KEY, JSON.stringify(next));
      } catch {
        // storage unavailable (private mode); the draft still lives in memory
      }
      return next;
    });
  }, []);

  const clear = useCallback(() => {
    setDraft(EMPTY);
    setPassword('');
    try {
      sessionStorage.removeItem(KEY);
    } catch {
      // ignore
    }
  }, []);

  const value = useMemo(
    () => ({ draft, update, password, setPassword, clear, finishing, setFinishing }),
    [draft, update, password, clear, finishing],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useOnboarding(): Value {
  const v = useContext(Ctx);
  if (!v) throw new Error('useOnboarding outside OnboardingProvider');
  return v;
}
