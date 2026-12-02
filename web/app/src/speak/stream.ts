import type { FeedbackTip, FreeSpeechResult, FreeSpeechTask, StreamCodec, WsServerMessage } from '../api/types';
import type { RealtimeSender } from '../attempts/realtime';

/** Largest binary frame payload (MAX_STREAM_FRAME_BYTES); each frame adds a 4-byte sequence number. */
export const MAX_FRAME_BYTES = 65_536;
/** Pause sending while more than this much audio is unacknowledged (STREAM_WINDOW_MS). */
export const WINDOW_MS = 5_000;

export function codecFor(mimeType: string): StreamCodec {
  const m = mimeType.toLowerCase();
  if (m.includes('mp4') || m.includes('aac')) return 'mp4_aac';
  if (m.includes('ogg')) return 'ogg_opus';
  return 'webm_opus';
}

/** One binary frame: u32 big-endian `seq`, then the audio bytes. */
export function frame(seq: number, bytes: Uint8Array): ArrayBuffer {
  const out = new Uint8Array(4 + bytes.byteLength);
  new DataView(out.buffer).setUint32(0, seq, false);
  out.set(bytes, 4);
  return out.buffer;
}

/** Splits encoded audio into frames of at most MAX_FRAME_BYTES. */
export function split(bytes: Uint8Array, max = MAX_FRAME_BYTES): Uint8Array[] {
  const out: Uint8Array[] = [];
  for (let i = 0; i < bytes.byteLength; i += max) out.push(bytes.subarray(i, Math.min(bytes.byteLength, i + max)));
  return out;
}

export interface StreamHandlers {
  onAck?: (attemptId: string, receivedMs: number, maxMs: number) => void;
  onPartial?: (r: FreeSpeechResult) => void;
  onResult?: (r: FreeSpeechResult, feedback: FeedbackTip[], attemptId: string) => void;
  onError?: (code: string, detail: string) => void;
}

export interface StreamOptions {
  task: FreeSpeechTask;
  itemId: string | null;
  conversationId: string | null;
  attemptId: string | null;
  codec: StreamCodec;
  /** Audio duration of one pushed chunk (the recorder timeslice), for the backpressure window. */
  chunkMs: number;
}

/**
 * Streams encoded audio over /v1/ws (`stream.start`, binary frames, `stream.end`) and routes
 * `stream.ack` / `stream.partial` / `free_speech.result` / `error` for this stream to the handlers.
 * Frames wait while more than WINDOW_MS of audio is unacknowledged and flush as acks arrive.
 */
export class AudioStream {
  readonly streamId = crypto.randomUUID();
  attemptId: string | null;
  private seq = -1;
  private ackSeq: number | null = null;
  private queue: { seq: number; data: ArrayBuffer; ms: number }[] = [];
  /** Audio ms attributed to each sent frame seq, to measure the unacked window. */
  private sentMs = new Map<number, number>();
  private startMsgId: string | null = null;
  private unsub: (() => void) | null = null;
  private ended = false;
  private done = false;
  private readonly rt: RealtimeSender;
  private readonly opts: StreamOptions;
  private readonly h: StreamHandlers;

  constructor(rt: RealtimeSender, opts: StreamOptions, handlers: StreamHandlers) {
    this.rt = rt;
    this.opts = opts;
    this.h = handlers;
    this.attemptId = opts.attemptId;
  }

  /** Sends `stream.start`; false when the socket is not open. */
  start(): boolean {
    this.unsub = this.rt.subscribe((m) => this.onMessage(m));
    this.startMsgId = this.rt.send('stream.start', {
      stream_id: this.streamId,
      task: this.opts.task,
      item_id: this.opts.itemId,
      conversation_id: this.opts.conversationId,
      attempt_id: this.opts.attemptId,
      codec: this.opts.codec,
    });
    if (!this.startMsgId) {
      this.close();
      return false;
    }
    return true;
  }

  private chain: Promise<void> = Promise.resolve();

  /** Queues one recorder chunk (in order, even though reading a Blob is async). */
  push(chunk: Blob): Promise<void> {
    this.chain = this.chain.then(() => this.pushNow(chunk));
    return this.chain;
  }

  private async pushNow(chunk: Blob): Promise<void> {
    const bytes = new Uint8Array(await chunk.arrayBuffer());
    const parts = split(bytes);
    for (const p of parts) {
      const seq = ++this.seq;
      this.queue.push({ seq, data: frame(seq, p), ms: this.opts.chunkMs / parts.length });
    }
    this.flush();
  }

  /** Unacknowledged audio (ms) currently in flight. */
  inFlightMs(): number {
    let ms = 0;
    for (const [seq, v] of this.sentMs) if (this.ackSeq === null || seq > this.ackSeq) ms += v;
    return ms;
  }

  private flush() {
    while (this.queue.length && this.inFlightMs() < WINDOW_MS) {
      const f = this.queue[0];
      if (!this.rt.sendBinary(f.data)) return;
      this.queue.shift();
      this.sentMs.set(f.seq, f.ms);
    }
    if (this.ended && !this.queue.length) this.sendEnd();
  }

  private endSent = false;
  private sendEnd() {
    if (this.endSent) return;
    this.endSent = true;
    this.rt.send('stream.end', { stream_id: this.streamId, last_seq: Math.max(0, this.seq) });
  }

  /** End of speech: the rest of the queue is sent, then `stream.end`. */
  end(): Promise<void> {
    this.chain = this.chain.then(() => {
      this.ended = true;
      this.flush();
    });
    return this.chain;
  }

  cancel() {
    if (!this.done) this.rt.send('stream.cancel', { stream_id: this.streamId });
    this.close();
  }

  close() {
    this.done = true;
    this.unsub?.();
    this.unsub = null;
  }

  private onMessage(m: WsServerMessage) {
    if (this.done) return;
    switch (m.type) {
      case 'stream.ack':
        if (m.payload.stream_id !== this.streamId) return;
        this.attemptId = m.payload.attempt_id;
        this.ackSeq = m.payload.received_seq;
        for (const seq of [...this.sentMs.keys()]) if (this.ackSeq !== null && seq <= this.ackSeq) this.sentMs.delete(seq);
        this.h.onAck?.(m.payload.attempt_id, m.payload.received_ms, m.payload.max_duration_ms);
        this.flush();
        return;
      case 'stream.partial':
        if (m.payload.stream_id === this.streamId) this.h.onPartial?.(m.payload.result);
        return;
      case 'free_speech.result':
        if (m.payload.stream_id === this.streamId || (this.attemptId && m.payload.attempt_id === this.attemptId)) {
          this.h.onResult?.(m.payload.result, m.payload.feedback, m.payload.attempt_id);
          this.close();
        }
        return;
      case 'error':
        // Errors for this stream answer `stream.start` (in_reply_to set), or arrive unprompted while it
        // is live (in_reply_to null, e.g. `audio_silent` after `stream.end`). Errors that answer some
        // other message are not ours.
        if (!m.payload.in_reply_to || m.payload.in_reply_to === this.startMsgId) {
          this.h.onError?.(m.payload.code, m.payload.detail);
          this.close();
        }
        return;
      default:
    }
  }
}
