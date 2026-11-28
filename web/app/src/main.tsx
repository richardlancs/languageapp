import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { BrowserRouter } from 'react-router';
import { App } from './App';
import { AuthProvider } from './auth/AuthContext';
import { initialLocale, setLocale } from './i18n/i18n';
import { OnboardingProvider } from './onboarding/OnboardingContext';
import { registerServiceWorker } from './offline/registerSw';
import './styles/app.css';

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
