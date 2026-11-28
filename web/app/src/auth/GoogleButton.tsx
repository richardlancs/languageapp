import { config } from '../config';

/** Shown only when the backend has OAuth configured (VITE_OAUTH_GOOGLE_ENABLED). */
export function GoogleButton() {
  if (!config.oauthGoogleEnabled) return null;
  return (
    <>
      <a className="btn" href={config.oauthGoogleStartUrl} style={{ width: '100%' }}>
        Continue with Google
      </a>
      <div className="divider">or use email</div>
    </>
  );
}
