import type { ReactNode } from 'react';
import { Navigate, NavLink, Outlet, Route, Routes, useLocation } from 'react-router';
import { Account } from './auth/Account';
import { isOnboarded, useAuth } from './auth/AuthContext';
import { LogIn } from './auth/LogIn';
import { SignUp } from './auth/SignUp';
import { Legal } from './components/Legal';
import { GuestLayout } from './landing/GuestLayout';
import { LanguagePill } from './landing/LanguagePill';
import appHeader from './components/AppHeader.module.css';
import { Landing } from './landing/Landing';
import { RouteA11y } from './components/RouteA11y';
import { PageSkeleton } from './components/ui';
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
import { CourseDetailPage } from './courses/CourseDetailPage';
import { CoursesPage } from './courses/CoursesPage';
import { BillingPage, PricingPage } from './billing/Billing';
import { LocaleSync } from './i18n/LocaleSwitcher';
import { useT } from './i18n/useT';
import { Icon, type IconName } from './components/Icon';
import { DeletionPending } from './privacy/DeletionPending';
import { PrivacyPage } from './privacy/PrivacyPage';
import { ReportsPage } from './reports/ReportsPage';
import { ConversationPage } from './speak/ConversationPage';
import { FreeSpeechPage } from './speak/FreeSpeechPage';
import { SpeakHub } from './speak/SpeakHub';
import { OfflineDrill, OfflineHome } from './offline/OfflinePractice';
import { OfflineSync } from './offline/OfflineSync';
import { useOnline } from './offline/useOnline';

const NAV: { to: string; label: string; icon: IconName; end?: boolean }[] = [
  { to: '/today', label: 'nav.today', icon: 'home' },
  { to: '/courses', label: 'nav.courses', icon: 'path' },
  { to: '/practice', label: 'nav.practice', icon: 'target', end: true },
  { to: '/speak', label: 'nav.speak', icon: 'coach', end: true },
  { to: '/progress', label: 'nav.progress', icon: 'trend-up' },
];

/**
 * `focus`: a screen to concentrate on (no language switch, no nav). `bare`: also no app bar, because
 * the screen has its own FocusHeader with the one way out (drill, lesson, free speech, conversation).
 */
function Shell({ nav, focus, bare }: { nav: boolean; focus?: boolean; bare?: boolean }) {
  const { t } = useT();
  const online = useOnline();
  // Today is a dashboard: it gets the full width beside the nav.
  const wide = useLocation().pathname === '/today';
  return (
    <div className={`shell${nav ? '' : ' no-nav'}`}>
      <a className="skip-link" href="#main">
        {t('shell.skip')}
      </a>
      {bare ? null : (
      <header className={`topbar ${appHeader.bar}${nav ? ` ${appHeader.withNav}` : ''}`}>
        <div className={appHeader.inner}>
          <a className="brand" href="/">
            {t('shell.brand')}
          </a>
          <div className="topbar-end">
            {/* Lessons and drills are focus screens: no language switch to tap by mistake. */}
            {focus ? null : <LanguagePill />}
            {nav ? (
              <NavLink to="/account" className="account-link" aria-label={t('nav.account')}>
                <Icon name="user" />
                <span className="account-label" aria-hidden="true">
                  {t('nav.account')}
                </span>
              </NavLink>
            ) : null}
          </div>
        </div>
      </header>
      )}
      {!online ? (
        <p className="offline-banner" role="status">
          {t('offline.banner')} <a href="/offline">{t('offline.link')}</a>
        </p>
      ) : null}
      {nav ? (
        <nav className="nav" aria-label={t('nav.label')}>
          {NAV.map((n) => (
            <NavLink key={n.to} to={n.to} end={n.end}>
              <Icon name={n.icon} />
              <span>{t(n.label)}</span>
            </NavLink>
          ))}
        </nav>
      ) : null}
      <main id="main" className={`shell-main${focus ? ' focus-mode' : ''}${wide ? ' wide' : ''}`} tabIndex={-1}>
        <Outlet />
      </main>
    </div>
  );
}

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
      <Route element={<Shell nav={false} />}>
        <Route path="onboarding/language" element={<OnboardingGate><LanguageStep /></OnboardingGate>} />
        <Route path="onboarding/goal" element={<OnboardingGate><GoalStep /></OnboardingGate>} />
        <Route path="onboarding/consent" element={<OnboardingGate><ConsentStep /></OnboardingGate>} />
        <Route path="onboarding/mic" element={<RequireAuth><MicCheckStep /></RequireAuth>} />
        <Route path="legal/:doc" element={<Legal />} />
        <Route path="pricing" element={<PricingPage />} />
        <Route path="offline" element={<OfflineHome />} />
      </Route>
      <Route element={<Shell nav={false} focus />}>
        <Route path="offline/:itemId" element={<OfflineDrill />} />
        {/* Placement keeps the app bar until it adopts components/FocusHeader (then move it to the bare group). */}
        <Route path="placement" element={<RequireReady><Placement /></RequireReady>} />
        <Route path="practice/:itemId/result/:attemptId" element={<RequireReady><Results /></RequireReady>} />
        <Route path="session/:sessionId/summary" element={<RequireReady><SessionSummaryPage /></RequireReady>} />
      </Route>
      {/* These have their own FocusHeader (close button, Escape): no app bar, so one exit only. */}
      <Route element={<Shell nav={false} focus bare />}>
        <Route path="practice/:itemId" element={<RequireReady><Drill /></RequireReady>} />
        <Route path="session/:sessionId" element={<RequireReady><SessionPage /></RequireReady>} />
        <Route path="speak/free/:itemId" element={<RequireReady><FreeSpeechPage /></RequireReady>} />
        <Route path="speak/conversation/:conversationId" element={<RequireReady><ConversationPage /></RequireReady>} />
      </Route>
      <Route element={<Shell nav />}>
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
    </>
  );
}
