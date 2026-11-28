import type { components } from './schema';

type S = components['schemas'];
export type Me = S['Me'];
export type Item = S['Item'];
export type ItemKind = S['ItemKind'];
export type Accent = S['Accent'];
export type ConsentType = S['ConsentType'];
export type ConsentDecision = S['ConsentDecision'];
export type ErrorCode = S['ErrorCode'];
export type Problem = S['Problem'];
export type Attempt = S['Attempt'];
export type AttemptCreated = S['AttemptCreated'];
export type AttemptFailure = S['AttemptFailure'];
export type AttemptStatus = S['AttemptStatus'];
export type ScoringResult = S['ScoringResult'];
export type WordScore = S['WordScore'];
export type PhoneScore = S['PhoneScore'];
export type FeedbackTip = S['FeedbackTip'];
export type ReferenceAudio = S['ReferenceAudio'];
export type RegisterRequest = S['RegisterRequest'];
export type PublicConfig = S['PublicConfig'];
export type ItemWord = S['ItemWord'];

/** Server-to-client WebSocket frames (openapi/ws-messages.schema.json). */
export type WsEnvelope<T extends string, P> = { type: T; id: string; ts: string; payload: P };
export type WsServerMessage =
  | WsEnvelope<'attempt.status', { attempt_id: string; status: AttemptStatus; failure: AttemptFailure | null }>
  | WsEnvelope<'attempt.result', { attempt_id: string; result: ScoringResult; feedback: FeedbackTip[] }>
  | WsEnvelope<'coach.delta', { attempt_id: string; seq: number; text_delta: string; done: boolean }>
  | WsEnvelope<'coach.done', S['CoachMessage']>
  | WsEnvelope<'error', { code: ErrorCode; detail: string; in_reply_to?: string | null }>
  | WsEnvelope<'pong', { in_reply_to: string }>;

// Phase 2 (OpenAPI 1.1.0-draft.1)
export type SkillId = S['SkillId'];
export type Session = S['Session'];
export type SessionNext = S['SessionNext'];
export type SessionSummary = S['SessionSummary'];
export type ItemChoice = S['ItemChoice'];
export type ChoiceReason = S['ChoiceReason'];
export type PlacementStep = S['PlacementStep'];
export type PlacementResult = S['PlacementResult'];
export type ProgressSummary = S['ProgressSummary'];
export type SkillProgress = S['SkillProgress'];
export type SkillHistory = S['SkillHistory'];
export type Activity = S['Activity'];
export type Streak = S['Streak'];
export type ProsodyDetail = S['ProsodyDetail'];
export type SyllableProsody = S['SyllableProsody'];
export type StressScore = S['StressScore'];
export type ProsodyScore = S['ProsodyScore'];
export type CoachMessage = S['CoachMessage'];
