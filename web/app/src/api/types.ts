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
  | WsEnvelope<'pong', { in_reply_to: string }>
  // Phase 3 (P3-BE-2)
  | WsEnvelope<'stream.ack', { stream_id: string; attempt_id: string; received_seq: number | null; received_ms: number; max_duration_ms: number }>
  | WsEnvelope<'stream.partial', { stream_id: string; result: FreeSpeechResult }>
  | WsEnvelope<'free_speech.result', { attempt_id: string; stream_id: string | null; result: FreeSpeechResult; feedback: FeedbackTip[] }>
  | WsEnvelope<'conversation.turn', { conversation_id: string; turn: ConversationTurn }>
  | WsEnvelope<'conversation.status', { conversation_id: string; status: ConversationStatus }>;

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

// Phase 3 (OpenAPI 1.2.0-draft.1)
export type FreeSpeechTask = S['FreeSpeechTask'];
export type FreeSpeechResult = S['FreeSpeechResult'];
export type FreeSpeechWord = S['FreeSpeechWord'];
export type LowConfidenceRegion = S['LowConfidenceRegion'];
export type IntelligibilityScore = S['IntelligibilityScore'];
export type IntelligibilityTrend = S['IntelligibilityTrend'];
export type StreamCodec = 'webm_opus' | 'ogg_opus' | 'mp4_aac' | 'pcm16le_16k';
export type Scenario = S['Scenario'];
export type Conversation = S['Conversation'];
export type ConversationTurn = S['ConversationTurn'];
export type ConversationStatus = S['ConversationStatus'];
export type ConversationSummary = S['ConversationSummary'];
export type WeeklyReport = S['WeeklyReport'];
export type WeeklyGoal = S['WeeklyGoal'];
export type GoalKind = S['GoalKind'];
export type Plan = S['Plan'];
export type PlanPrice = S['PlanPrice'];
export type EntitlementState = S['EntitlementState'];
export type BillingInterval = S['BillingInterval'];
export type DsarJob = S['DsarJob'];
export type Recast = S['Recast'];
export type RecentAttempt = S['RecentAttempt'];
export type RecentRecordings = S['RecentRecordings'];
export type UiEventName = S['UiEvent']['name'];
