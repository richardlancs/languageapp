import { useEffect } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { useAuth } from '../auth/AuthContext';
import { useOnboarding } from './OnboardingContext';
import { t } from '../i18n/i18n';

/**
 * The password lives in memory only, so after a reload mid-onboarding the account cannot be created.
 * Send the learner back to sign-up (email already filled in, a message under the password field)
 * and remember which step they were on, so they come back to it afterwards.
 */
export function useResumeGuard(step: string): boolean {
  const { me } = useAuth();
  const { draft, password, update } = useOnboarding();
  const nav = useNavigate();
  const lost = me === null && !password && !!draft.email;
  useEffect(() => {
    if (!lost) return;
    update({ resume: step });
    nav('/signup', { replace: true, state: { error: { field: 'password', message: t('onboarding.resume.password') } } });
  }, [lost, step, update, nav]);
  return lost;
}

/** On the first step: after sign-up, jump on to the step the learner had reached before the reload. */
export function useResumeJump() {
  const { password, draft, update } = useOnboarding();
  const nav = useNavigate();
  const loc = useLocation();
  useEffect(() => {
    if (!password || !draft.resume) return;
    const to = draft.resume;
    update({ resume: null });
    if (to !== loc.pathname) nav(to, { replace: true });
  }, [password, draft.resume, loc.pathname, update, nav]);
}
