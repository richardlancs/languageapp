/** Build-time configuration. Every value here is public (VITE_*). */
export const config = {
  /** Version of the policy texts shown on the consent screen. */
  policyVersion: '2026-11-01',
  /** Phase 1 recording limit (OpenAPI: at most 30 s and 2 MiB). */
  maxRecordingMs: 30_000,
  minRecordingMs: 400,
  /** Stop automatically after this much silence once speech was heard (components.md). */
  autoStopSilenceMs: 1_200,
  /** Below this phone confidence the UI shows no verdict. */
  confidenceThreshold: 0.5,
  /** "All clear" is only said when at most this share of sounds was not judged. */
  maxUnsureShare: 0.1,
  /** Free-speech word bands (0-100) for words with no phone levels (results from before Phase 5A). */
  freeSpeechBands: { good: 80, close: 55 },
} as const;
