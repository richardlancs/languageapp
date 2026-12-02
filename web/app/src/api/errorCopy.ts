import type { AnyErrorCode } from './client';
import { t } from '../i18n/i18n';

/** What the learner can do next. */
export type ErrorAction = 'record_again' | 'retry' | 'sign_in' | 'open_account' | 'fix_mic' | 'back_to_list' | 'upgrade' | 'none';

export interface ErrorCopy {
  readonly title: string;
  readonly body: string;
  readonly action: ErrorAction;
}

/**
 * Next step for every API ErrorCode plus the client-side codes. The `Record` type makes this
 * exhaustive: adding a code to openapi.yaml and regenerating fails the typecheck until it has copy.
 * Wording lives in the i18n catalog as `error.<code>.title` / `error.<code>.body`.
 * Tone: coach, never blame. Say what happened and the one thing to do next.
 */
const ACTIONS: Record<AnyErrorCode, ErrorAction> = {
  audio_silent: 'record_again',
  audio_clipped: 'record_again',
  audio_too_short: 'record_again',
  audio_too_long: 'record_again',
  audio_undecodable: 'record_again',
  unsupported_media_type: 'record_again',
  payload_too_large: 'record_again',
  scoring_timeout: 'retry',
  scoring_unavailable: 'retry',
  rate_limited: 'retry',
  consent_required: 'open_account',
  age_not_confirmed: 'open_account',
  unauthenticated: 'sign_in',
  invalid_credentials: 'none',
  email_taken: 'sign_in',
  validation_failed: 'none',
  bad_request: 'retry',
  forbidden: 'sign_in',
  not_found: 'back_to_list',
  invalid_state: 'record_again',
  idempotency_key_reused: 'record_again',
  internal: 'retry',
  quota_exceeded: 'upgrade',
  plan_required: 'upgrade',
  asr_unavailable: 'retry',
  tts_unavailable: 'none',
  reauth_required: 'sign_in',
  network: 'retry',
  // Pages that stream show their own Try again (once) and a way back to Speak.
  realtime_unavailable: 'none',
  mic_denied: 'fix_mic',
  mic_unavailable: 'fix_mic',
  mic_not_supported: 'none',
  recording_failed: 'record_again',
};

function entry(code: AnyErrorCode): ErrorCopy {
  return {
    get title() {
      return t(`error.${code}.title`);
    },
    get body() {
      return t(`error.${code}.body`);
    },
    action: ACTIONS[code],
  };
}

export const ERROR_COPY = Object.fromEntries(
  (Object.keys(ACTIONS) as AnyErrorCode[]).map((c) => [c, entry(c)]),
) as Record<AnyErrorCode, ErrorCopy>;

export function errorCopy(code: string): ErrorCopy {
  return (ERROR_COPY as Record<string, ErrorCopy>)[code] ?? ERROR_COPY.internal;
}

/** Browser-specific steps to re-allow the microphone. */
export function micFixSteps(userAgent: string): string[] {
  const ua = userAgent.toLowerCase();
  let k = 'other';
  if (/iphone|ipad|ipod/.test(ua)) k = 'ios';
  else if (ua.includes('firefox')) k = 'firefox';
  else if (ua.includes('safari') && !ua.includes('chrome')) k = 'safari';
  else if (ua.includes('android')) k = 'android';
  return [1, 2, 3].map((i) => t(`micFix.${k}.${i}`));
}
