import type { ReactNode } from 'react';
import { Navigate, NavLink, Outlet, Route, Routes, useLocation } from 'react-router';
import { Account } from './auth/Account';
import { isOnboarded, useAuth } from './auth/AuthContext';
import { LogIn } from './auth/LogIn';
import { SignUp } from './auth/SignUp';
import { Welcome } from './auth/Welcome';
import { Legal } from './components/Legal';
import { Spinner } from './components/ui';
import { ConsentStep } from './onboarding/ConsentStep';
import { GoalStep } from './onboarding/GoalStep';
import { LanguageStep } from './onboarding/LanguageStep';
import { MicCheckStep } from './onboarding/MicCheckStep';
import { useOnboarding } from './onboarding/OnboardingContext';
import { Drill } from './practice/Drill';
import { PracticeList } from './practice/PracticeList';
import { Progress } from './progress/Progress';
import { Results } from './results/Results';
import { Placement } from './session/Placement';
import { SessionPage } from './session/SessionPage';
import { SessionSummaryPage } from './session/SessionSummaryPage';
import { Today } from './session/Today';

function Shell({ nav, focus }: { nav: boolean; focus?: boolean }) {
  return (
    <div className={`shell${nav ? '' : ' no-nav'}`}>
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <header className="topbar">
        <a className="brand" href="/">
          Clearspeak
        </a>
      </header>
      {nav ? (
        <nav className="nav" aria-label="Main">
          <NavLink to="/today">Today</NavLink>
          <NavLink to="/practice" end>
            Practice
          </NavLink>
          <NavLink to="/progress">Progress</NavLink>
          <NavLink to="/account">Account</NavLink>
        </nav>
      ) : null}
      <main id="main" className={`shell-main${focus ? ' focus-mode' : ''}`} tabIndex={-1}>
        <Outlet />
      </main>
    </div>
  );
}

function Loading() {
  return (
    <div style={{ padding: 32 }}>
      <Spinner label="Loading…" />
    </div>
  );
}

/** Signed out only (welcome, sign up, log in). */
function GuestOnly({ children }: { children: ReactNode }) {
  const { me } = useAuth();
  if (me === undefined) return <Loading />;
  if (me) return <Navigate to={isOnboarded(me) ? '/today' : '/onboarding/language'} replace />;
  return children;
}

/** Signed in and onboarded. */
function RequireReady({ children }: { children: ReactNode }) {
  const { me } = useAuth();
  const loc = useLocation();
  if (me === undefined) return <Loading />;
  if (!me) return <Navigate to="/welcome" replace state={{ from: loc.pathname }} />;
  if (!isOnboarded(me)) return <Navigate to="/onboarding/language" replace />;
  return children;
}

function RequireAuth({ children }: { children: ReactNode }) {
  const { me } = useAuth();
  if (me === undefined) return <Loading />;
  if (!me) return <Navigate to="/welcome" replace />;
  return children;
}

/** Onboarding steps 1-3 work before the account exists (register needs their answers). */
function OnboardingGate({ children }: { children: ReactNode }) {
  const { me } = useAuth();
  const { finishing } = useOnboarding();
  if (me === undefined) return <Loading />;
  if (me && isOnboarded(me) && !finishing) return <Navigate to="/today" replace />;
  return children;
}

function Home() {
  const { me } = useAuth();
  if (me === undefined) return <Loading />;
  if (!me) return <Navigate to="/welcome" replace />;
  return <Navigate to={isOnboarded(me) ? '/today' : '/onboarding/language'} replace />;
}

export function App() {
  return (
    <Routes>
      <Route index element={<Home />} />
      <Route element={<Shell nav={false} />}>
        <Route path="welcome" element={<GuestOnly><Welcome /></GuestOnly>} />
        <Route path="signup" element={<GuestOnly><SignUp /></GuestOnly>} />
        <Route path="login" element={<GuestOnly><LogIn /></GuestOnly>} />
        <Route path="onboarding/language" element={<OnboardingGate><LanguageStep /></OnboardingGate>} />
        <Route path="onboarding/goal" element={<OnboardingGate><GoalStep /></OnboardingGate>} />
        <Route path="onboarding/consent" element={<OnboardingGate><ConsentStep /></OnboardingGate>} />
        <Route path="onboarding/mic" element={<RequireAuth><MicCheckStep /></RequireAuth>} />
        <Route path="legal/:doc" element={<Legal />} />
      </Route>
      <Route element={<Shell nav={false} focus />}>
        <Route path="practice/:itemId" element={<RequireReady><Drill /></RequireReady>} />
        <Route path="practice/:itemId/result/:attemptId" element={<RequireReady><Results /></RequireReady>} />
        <Route path="placement" element={<RequireReady><Placement /></RequireReady>} />
        <Route path="session/:sessionId" element={<RequireReady><SessionPage /></RequireReady>} />
        <Route path="session/:sessionId/summary" element={<RequireReady><SessionSummaryPage /></RequireReady>} />
      </Route>
      <Route element={<Shell nav />}>
        <Route path="today" element={<RequireReady><Today /></RequireReady>} />
        <Route path="practice" element={<RequireReady><PracticeList /></RequireReady>} />
        <Route path="progress" element={<RequireReady><Progress /></RequireReady>} />
        <Route path="account" element={<RequireAuth><Account /></RequireAuth>} />
        <Route path="*" element={<section><h1>Page not found</h1><p className="lead"><a href="/">Go to the start</a></p></section>} />
      </Route>
    </Routes>
  );
}
