import { useEffect, useState } from 'react';
import { api, call } from '../api/client';
import type { PublicConfig } from '../api/types';
import { useT } from '../i18n/useT';

let cached: Promise<PublicConfig | null> | null = null;

/** Public feature flags from GET /v1/config, fetched once per page load. */
export function loadPublicConfig(): Promise<PublicConfig | null> {
  cached ??= call(api.GET('/v1/config')).catch(() => {
    cached = null;
    return null;
  });
  return cached;
}

/** "Continue with Google", shown only when the backend reports Google sign-in as configured. */
export function GoogleButton() {
  const { t } = useT();
  const [enabled, setEnabled] = useState(false);
  useEffect(() => {
    let cancelled = false;
    void loadPublicConfig().then((c) => !cancelled && setEnabled(!!c?.oauth.google));
    return () => {
      cancelled = true;
    };
  }, []);
  if (!enabled) return null;
  // After the callback the app's start page routes to onboarding or practice.
  const href = `/v1/auth/oauth/google/start?return_to=${encodeURIComponent('/')}`;
  return (
    <>
      <a className="btn" href={href} style={{ width: '100%' }}>
        {t('auth.google.continue')}
      </a>
      <div className="divider">{t('auth.google.orEmail')}</div>
    </>
  );
}
