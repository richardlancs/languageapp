import { lazy, Suspense, useEffect, type ReactNode } from 'react';
import { Navigate, Route, Routes, useLocation } from 'react-router';
import { RouteErrorBoundary } from './components/RouteErrorBoundary';
import { AppShell } from './shell/AppShell';
import { isOnboarded, useAuth } from './auth/AuthContext';
import { LogIn } from './auth/LogIn';
import { SignUp } from './auth/SignUp';
import { GuestLayout } from './landing/GuestLayout';
import { RouteA11y } from './components/RouteA11y';
import { PageSkeleton } from './components/ui';
import { ConsentStep } from './onboarding/ConsentStep';
import { GoalStep } from './onboarding/GoalStep';
import { LanguageStep } from './onboarding/LanguageStep';
import { MicCheckStep } from './onboarding/MicCheckStep';
import { useOnboarding } from './onboarding/OnboardingContext';
import { LocaleSync } from './i18n/LocaleSwitcher';
import { useT } from './i18n/useT';
import { DeletionPending } from './privacy/DeletionPending';
import { OfflineSync } from './offline/OfflineSync';

/** Route-level code splitting: each screen is its own chunk, so the landing and the app load only what they show. */
const Account = lazy(() => import('./auth/Account').then((m) => ({ default: m.Account })));
const Legal = lazy(() => import('./components/Legal').then((m) => ({ default: m.Legal })));
const Landing = lazy(() => import('./landing/Landing').then((m) => ({ default: m.Landing })));
const Drill = lazy(() => import('./practice/Drill').then((m) => ({ default: m.Drill })));
const PracticeList = lazy(() => import('./practice/PracticeList').then((m) => ({ default: m.PracticeList })));
const Progress = lazy(() => import('./progress/Progress').then((m) => ({ default: m.Progress })));
const Results = lazy(() => import('./results/Results').then((m) => ({ default: m.Results })));
const Placement = lazy(() => import('./session/Placement').then((m) => ({ default: m.Placement })));
const SessionPage = lazy(() => import('./session/SessionPage').then((m) => ({ default: m.SessionPage })));
const SessionSummaryPage = lazy(() => import('./session/SessionSummaryPage').then((m) => ({ default: m.SessionSummaryPage })));
const Today = lazy(() => import('./session/Today').then((m) => ({ default: m.Today })));
const CourseDetailPage = lazy(() => import('./courses/CourseDetailPage').then((m) => ({ default: m.CourseDetailPage })));
const CoursesPage = lazy(() => import('./courses/CoursesPage').then((m) => ({ default: m.CoursesPage })));
const PrivacyPage = lazy(() => import('./privacy/PrivacyPage').then((m) => ({ default: m.PrivacyPage })));
const ReportsPage = lazy(() => import('./reports/ReportsPage').then((m) => ({ default: m.ReportsPage })));
const ConversationPage = lazy(() => import('./speak/ConversationPage').then((m) => ({ default: m.ConversationPage })));
const FreeSpeechPage = lazy(() => import('./speak/FreeSpeechPage').then((m) => ({ default: m.FreeSpeechPage })));
const SpeakHub = lazy(() => import('./speak/SpeakHub').then((m) => ({ default: m.SpeakHub })));
const BillingPage = lazy(() => import('./billing/Billing').then((m) => ({ default: m.BillingPage })));
const PricingPage = lazy(() => import('./billing/Billing').then((m) => ({ default: m.PricingPage })));
const OfflineDrill = lazy(() => import('./offline/OfflinePractice').then((m) => ({ default: m.OfflineDrill })));
const OfflineHome = lazy(() => import('./offline/OfflinePractice').then((m) => ({ default: m.OfflineHome })));

function Loading() {
  const { t } = useT();
  return (
    <div style={{ padding: 32 }}>
      <PageSkeleton label={t('shell.loading')} />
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

function NotFound() {
  const { t } = useT();
  return (
    <section>
      <h1>{t('notFound.title')}</h1>
      <p className="lead">
        <a href="/" style={{ display: 'inline-flex', alignItems: 'center', minHeight: 44 }}>{t('notFound.link')}</a>
      </p>
    </section>
  );
}

export function App() {
  const { me } = useAuth();
  const loc = useLocation();
  // Signed in: warm the core loop's code at idle, so the first drill opens as fast as it did in one bundle.
  useEffect(() => {
    if (!me) return;
    const idle = window.requestIdleCallback ?? ((cb: () => void) => window.setTimeout(cb, 1500));
    idle(() => {
      void import('./practice/Drill').catch(() => undefined);
      void import('./results/Results').catch(() => undefined);
      void import('./session/SessionPage').catch(() => undefined);
    });
  }, [me]);
  // Deletion scheduled (7-day grace period): nothing of the app but the cancel screen.
  if (me?.deletion_scheduled_for) {
    return (
      <>
        <LocaleSync />
        <DeletionPending me={me} />
      </>
    );
  }
  return (
    <>
    <LocaleSync />
    <OfflineSync />
    <RouteA11y />
    <RouteErrorBoundary resetKey={loc.pathname}>
    <Suspense fallback={<Loading />}>
    <Routes>
      <Route index element={<Home />} />
      <Route path="welcome" element={<GuestOnly><Landing /></GuestOnly>} />
      {/* Sign up and log in share the landing page's header and room (and its page transition). */}
      <Route element={<GuestLayout link="login" />}>
        <Route path="signup" element={<GuestOnly><SignUp /></GuestOnly>} />
      </Route>
      <Route element={<GuestLayout link="signup" />}>
        <Route path="login" element={<GuestOnly><LogIn /></GuestOnly>} />
      </Route>
      <Route element={<AppShell nav={false} />}>
        <Route path="onboarding/language" element={<OnboardingGate><LanguageStep /></OnboardingGate>} />
        <Route path="onboarding/goal" element={<OnboardingGate><GoalStep /></OnboardingGate>} />
        <Route path="onboarding/consent" element={<OnboardingGate><ConsentStep /></OnboardingGate>} />
        <Route path="onboarding/mic" element={<RequireAuth><MicCheckStep /></RequireAuth>} />
        <Route path="legal/:doc" element={<Legal />} />
        <Route path="pricing" element={<PricingPage />} />
        <Route path="offline" element={<OfflineHome />} />
      </Route>
      <Route element={<AppShell nav={false} focus />}>
        <Route path="offline/:itemId" element={<OfflineDrill />} />
        {/* Placement keeps the app bar until it adopts components/FocusHeader (then move it to the bare group). */}
        <Route path="placement" element={<RequireReady><Placement /></RequireReady>} />
        <Route path="practice/:itemId/result/:attemptId" element={<RequireReady><Results /></RequireReady>} />
        <Route path="session/:sessionId/summary" element={<RequireReady><SessionSummaryPage /></RequireReady>} />
      </Route>
      {/* These have their own FocusHeader (close button, Escape): no app bar, so one exit only. */}
      <Route element={<AppShell nav={false} focus bare />}>
        <Route path="practice/:itemId" element={<RequireReady><Drill /></RequireReady>} />
        <Route path="session/:sessionId" element={<RequireReady><SessionPage /></RequireReady>} />
        <Route path="speak/free/:itemId" element={<RequireReady><FreeSpeechPage /></RequireReady>} />
        <Route path="speak/conversation/:conversationId" element={<RequireReady><ConversationPage /></RequireReady>} />
      </Route>
      <Route element={<AppShell nav />}>
        <Route path="today" element={<RequireReady><Today /></RequireReady>} />
        <Route path="courses" element={<RequireReady><CoursesPage /></RequireReady>} />
        <Route path="courses/:courseId" element={<RequireReady><CourseDetailPage /></RequireReady>} />
        <Route path="practice" element={<RequireReady><PracticeList /></RequireReady>} />
        <Route path="progress" element={<RequireReady><Progress /></RequireReady>} />
        <Route path="speak" element={<RequireReady><SpeakHub /></RequireReady>} />
        <Route path="reports" element={<RequireReady><ReportsPage /></RequireReady>} />
        <Route path="account" element={<RequireAuth><Account /></RequireAuth>} />
        <Route path="account/billing" element={<RequireAuth><BillingPage /></RequireAuth>} />
        <Route path="account/privacy" element={<RequireAuth><PrivacyPage /></RequireAuth>} />
        <Route path="*" element={<NotFound />} />
      </Route>
    </Routes>
    </Suspense>
    </RouteErrorBoundary>
    </>
  );
}
