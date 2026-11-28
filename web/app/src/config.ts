/** Build-time configuration. Every value here is public (VITE_*). */
export const config = {
  oauthGoogleEnabled: import.meta.env.VITE_OAUTH_GOOGLE_ENABLED === 'true',
  oauthGoogleStartUrl: import.meta.env.VITE_OAUTH_GOOGLE_START_URL || '/v1/auth/oauth/google/start',
  /** Version of the policy texts shown on the consent screen. */
  policyVersion: '2026-11-01',
  /** Phase 1 recording limit (OpenAPI: at most 30 s and 2 MiB). */
  maxRecordingMs: 30_000,
  minRecordingMs: 400,
  /** Stop automatically after this much silence once speech was heard (components.md). */
  autoStopSilenceMs: 1_200,
  /** Below this phone confidence the UI shows no verdict. */
  confidenceThreshold: 0.5,
} as const;
