import type { FeedbackTip, Item, ScoringResult } from '../api/types';

/** Interface 1: GET /v1/drill-packs. Packs are immutable per (pack_id, version). */
export interface PackAudio {
  item_id: string;
  accent: 'us' | 'uk';
  url: string;
  sha256: string;
  bytes: number;
}

export interface DrillPack {
  pack_id: string;
  version: number | string;
  created_at: string;
  items: Item[];
  audio: PackAudio[];
  expires_at: string;
}

/** Interface 2: one row of the POST /v1/attempts/batch answer. */
export interface BatchAttemptAck {
  client_attempt_id: string;
  attempt_id: string;
  status: string;
}

/**
 * queued: saved on this device. uploading: in a batch request. uploaded: the server has it and is
 * scoring. scored: the server result arrived. failed: the server rejected it or scoring failed.
 */
export type QueueStatus = 'queued' | 'uploading' | 'uploaded' | 'scored' | 'failed';

export interface QueuedAttempt {
  client_attempt_id: string;
  item_id: string;
  item_text: string;
  /** ISO time the take was recorded. */
  recorded_at: string;
  mime_type: string;
  /** The take, kept only until the server has it. */
  audio: ArrayBuffer | null;
  /** On-device verdicts, when a local scorer exists. Never shown as a final result. */
  local_result?: unknown;
  status: QueueStatus;
  attempt_id: string | null;
  result: ScoringResult | null;
  feedback: FeedbackTip[];
  error: string | null;
}
