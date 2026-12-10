import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { reloadOnStaleChunks } from './components/RouteErrorBoundary';
import { BrowserRouter } from 'react-router';
import { App } from './App';
import { AuthProvider } from './auth/AuthContext';
import { initialLocale, setLocale } from './i18n/i18n';
import { OnboardingProvider } from './onboarding/OnboardingContext';
import { registerServiceWorker } from './offline/registerSw';
// Be Vietnam Pro (SIL OFL 1.1), self-hosted (P5-UX-1). Two weights only; each subset downloads
// only when its characters appear on the page (unicode-range), so English pages fetch Latin alone.
import '@fontsource/be-vietnam-pro/latin-400.css';
import '@fontsource/be-vietnam-pro/latin-600.css';
import '@fontsource/be-vietnam-pro/latin-ext-400.css';
import '@fontsource/be-vietnam-pro/latin-ext-600.css';
import '@fontsource/be-vietnam-pro/vietnamese-400.css';
import '@fontsource/be-vietnam-pro/vietnamese-600.css';
// JetBrains Mono (SIL OFL 1.1): the technical voice (captions, timecodes, keyboard hints). One weight.
import '@fontsource/jetbrains-mono/latin-400.css';
import '@fontsource/jetbrains-mono/vietnamese-400.css';
import './styles/app.css';

reloadOnStaleChunks();

function render() {
  createRoot(document.getElementById('root') as HTMLElement).render(
    <StrictMode>
      <BrowserRouter>
        <AuthProvider>
          <OnboardingProvider>
            <App />
          </OnboardingProvider>
        </AuthProvider>
      </BrowserRouter>
    </StrictMode>,
  );
}

registerServiceWorker();

// Load the UI language before the first paint (English if the catalog cannot load).
setLocale(initialLocale(), { persist: false }).catch(() => undefined).finally(render);
