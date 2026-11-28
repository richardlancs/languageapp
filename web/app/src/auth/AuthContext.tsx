import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { ApiError, api, call } from '../api/client';
import type { Me, RegisterRequest } from '../api/types';
import type { components } from '../api/schema';

type MePatch = components['schemas']['MePatch'];

interface AuthValue {
  /** undefined while the first GET /v1/me is in flight. */
  me: Me | null | undefined;
  refresh: () => Promise<Me | null>;
  login: (email: string, password: string) => Promise<Me>;
  register: (req: RegisterRequest) => Promise<Me>;
  logout: () => Promise<void>;
  updateMe: (patch: MePatch) => Promise<Me>;
}

const AuthContext = createContext<AuthValue | null>(null);

export const REQUIRED_CONSENTS = ['terms_of_service', 'privacy_policy', 'audio_processing'] as const;

/** Signed in and has what POST /v1/attempts needs (required consents, confirmed age). */
export function isOnboarded(me: Me): boolean {
  const granted = new Set(me.consents.filter((c) => c.granted).map((c) => c.type));
  return !!me.l1 && me.age_confirmed && REQUIRED_CONSENTS.every((t) => granted.has(t));
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const [me, setMe] = useState<Me | null | undefined>(undefined);

  const refresh = useCallback(async () => {
    try {
      const m = await call(api.GET('/v1/me'));
      setMe(m);
      return m;
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) {
        setMe(null);
        return null;
      }
      setMe((prev) => (prev === undefined ? null : prev));
      throw e;
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    call(api.GET('/v1/me'))
      .then((m) => !cancelled && setMe(m))
      .catch(() => !cancelled && setMe(null));
    return () => {
      cancelled = true;
    };
  }, []);

  const login = useCallback(async (email: string, password: string) => {
    const s = await call(api.POST('/v1/auth/login', { body: { email, password } }));
    setMe(s.user);
    return s.user;
  }, []);

  const register = useCallback(async (req: RegisterRequest) => {
    const s = await call(api.POST('/v1/auth/register', { body: req }));
    setMe(s.user);
    return s.user;
  }, []);

  const logout = useCallback(async () => {
    try {
      await call(api.POST('/v1/auth/logout'));
    } catch (e) {
      // Already signed out is fine; anything else still clears local state.
      if (!(e instanceof ApiError)) throw e;
    } finally {
      setMe(null);
    }
  }, []);

  const updateMe = useCallback(async (patch: MePatch) => {
    const m = await call(
      api.PATCH('/v1/me', { body: patch, headers: { 'Content-Type': 'application/merge-patch+json' } }),
    );
    setMe(m);
    return m;
  }, []);

  const value = useMemo(() => ({ me, refresh, login, register, logout, updateMe }), [me, refresh, login, register, logout, updateMe]);
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthValue {
  const v = useContext(AuthContext);
  if (!v) throw new Error('useAuth outside AuthProvider');
  return v;
}
