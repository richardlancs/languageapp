import type { AnyErrorCode } from './client';

/** What the learner can do next. */
export type ErrorAction = 'record_again' | 'retry' | 'sign_in' | 'open_account' | 'fix_mic' | 'back_to_list' | 'none';

export interface ErrorCopy {
  title: string;
  body: string;
  action: ErrorAction;
}

/**
 * Friendly copy for every API ErrorCode plus the client-side codes. The `Record` type makes this
 * exhaustive: adding a code to openapi.yaml and regenerating fails the typecheck until it has copy.
 * Tone: coach, never blame. Say what happened and the one thing to do next.
 */
export const ERROR_COPY: Record<AnyErrorCode, ErrorCopy> = {
  audio_silent: {
    title: "We couldn't hear you",
    body: 'Check that your microphone is on and not muted, move a little closer, then try again.',
    action: 'record_again',
  },
  audio_clipped: {
    title: 'That was a bit loud',
    body: 'The recording got distorted. Hold the microphone a little further away, or speak at your normal volume.',
    action: 'record_again',
  },
  audio_too_short: {
    title: 'That was very short',
    body: 'Press record, say the whole phrase, then stop. Start speaking once the timer is running.',
    action: 'record_again',
  },
  audio_too_long: {
    title: 'That recording was too long',
    body: 'Recordings can be up to 30 seconds. Say the phrase once, then stop.',
    action: 'record_again',
  },
  audio_undecodable: {
    title: "We couldn't read that recording",
    body: 'Something went wrong with the audio file. Please record again. If it keeps happening, try another browser.',
    action: 'record_again',
  },
  unsupported_media_type: {
    title: "This browser's audio format isn't supported",
    body: 'Please record again. If it keeps happening, try the latest Chrome, Safari, Firefox or Edge.',
    action: 'record_again',
  },
  payload_too_large: {
    title: 'That recording was too large',
    body: 'Please record a shorter take, under 30 seconds.',
    action: 'record_again',
  },
  scoring_timeout: {
    title: 'Scoring took too long',
    body: "That's on our side, not yours. Please try again.",
    action: 'retry',
  },
  scoring_unavailable: {
    title: 'Scoring is paused for a moment',
    body: "Our scoring service isn't available right now, so this take wasn't counted. Please try again in a minute.",
    action: 'retry',
  },
  rate_limited: {
    title: "Let's take a short breath",
    body: "You've sent a lot of recordings in a short time. Wait a few seconds, then try again.",
    action: 'retry',
  },
  consent_required: {
    title: 'We need your permission to score recordings',
    body: 'Turn on "Process my recordings to score them" in Account, then come back.',
    action: 'open_account',
  },
  age_not_confirmed: {
    title: 'Please confirm your age',
    body: 'Clearspeak is for adults aged 18 and over. Confirm your age to start recording.',
    action: 'open_account',
  },
  unauthenticated: {
    title: 'Please sign in again',
    body: 'Your session has ended. Sign in to carry on where you left off.',
    action: 'sign_in',
  },
  invalid_credentials: {
    title: "That email and password don't match",
    body: 'Check them and try again, or create a new account.',
    action: 'none',
  },
  email_taken: {
    title: 'That email already has an account',
    body: 'Log in instead, or sign up with a different email.',
    action: 'sign_in',
  },
  validation_failed: {
    title: 'Some details need a fix',
    body: 'Check the highlighted fields and try again.',
    action: 'none',
  },
  bad_request: {
    title: 'Something went wrong with that request',
    body: 'Please try again. If it keeps happening, reload the page.',
    action: 'retry',
  },
  forbidden: {
    title: "You can't do that right now",
    body: 'Try signing out and back in. If it keeps happening, contact support.',
    action: 'sign_in',
  },
  not_found: {
    title: "We couldn't find that",
    body: 'It may have been removed. Go back to the practice list and pick another one.',
    action: 'back_to_list',
  },
  invalid_state: {
    title: 'That take was already handled',
    body: 'Please record again.',
    action: 'record_again',
  },
  idempotency_key_reused: {
    title: 'That take was already sent',
    body: 'Please record again.',
    action: 'record_again',
  },
  internal: {
    title: 'Something went wrong on our side',
    body: "This take wasn't counted. Please try again.",
    action: 'retry',
  },
  // Phase 3 codes (openapi 1.2.0-draft.1). Placeholder copy; phase3/web owns the final wording.
  quota_exceeded: {
    title: "You've reached today's limit",
    body: 'Your daily practice allowance resets at midnight. Upgrade to keep going today.',
    action: 'open_account',
  },
  plan_required: {
    title: 'This is part of Plus',
    body: 'Upgrade your plan to use this feature.',
    action: 'open_account',
  },
  asr_unavailable: {
    title: 'Listening is paused for a moment',
    body: "We couldn't transcribe that answer right now, so it wasn't counted. Please try again in a minute.",
    action: 'retry',
  },
  tts_unavailable: {
    title: "Your partner's voice is unavailable",
    body: 'You can still read the reply and answer. Audio will come back shortly.',
    action: 'none',
  },
  reauth_required: {
    title: 'Please confirm it is you',
    body: 'For your safety, sign in again before making this change.',
    action: 'sign_in',
  },
  network: {
    title: 'You seem to be offline',
    body: 'Check your internet connection, then try again.',
    action: 'retry',
  },
  mic_denied: {
    title: 'Microphone blocked',
    body: 'Clearspeak needs your microphone to hear you. Allow it in your browser, then try again.',
    action: 'fix_mic',
  },
  mic_unavailable: {
    title: 'No microphone found',
    body: 'Plug in or turn on a microphone (or headset), then try again.',
    action: 'fix_mic',
  },
  mic_not_supported: {
    title: "This browser can't record audio",
    body: 'Please use the latest Chrome, Safari, Firefox or Edge.',
    action: 'none',
  },
  recording_failed: {
    title: 'Recording stopped unexpectedly',
    body: 'Please try again. Closing other apps that use the microphone can help.',
    action: 'record_again',
  },
};

export function errorCopy(code: string): ErrorCopy {
  return (ERROR_COPY as Record<string, ErrorCopy>)[code] ?? ERROR_COPY.internal;
}

/** Browser-specific steps to re-allow the microphone. */
export function micFixSteps(userAgent: string): string[] {
  const ua = userAgent.toLowerCase();
  const ios = /iphone|ipad|ipod/.test(ua);
  if (ios) return ['Open the Settings app, then Safari (or your browser).', 'Tap Microphone and choose Allow.', 'Come back here and reload the page.'];
  if (ua.includes('firefox')) return ['Click the microphone icon at the left of the address bar.', 'Clear the "Blocked" permission.', 'Reload the page and choose Allow.'];
  if (ua.includes('safari') && !ua.includes('chrome')) return ['Open Safari > Settings for This Website.', 'Set Microphone to Allow.', 'Reload the page.'];
  if (ua.includes('android')) return ['Tap the lock icon next to the address.', 'Tap Permissions, then Microphone, and choose Allow.', 'Reload the page.'];
  return ['Click the lock icon in the address bar.', 'Set Microphone to Allow.', 'Reload the page.'];
}
