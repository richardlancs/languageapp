import { config } from '../config';
import type { ClientErrorCode } from '../api/client';
import { meterLevel, NO_SPEECH_HINT_MS, rms, SPEECH_RMS } from './level';
import { pickMimeType } from './mime';

export type StopReason = 'user' | 'max_duration' | 'silence';
export type RecorderErrorCode = Exclude<ClientErrorCode, 'network' | 'realtime_unavailable'> | 'audio_too_short';

export interface Recording {
  blob: Blob;
  mimeType: string;
  durationMs: number;
  stopReason: StopReason;
}

export type RecorderState =
  | { kind: 'idle' }
  | { kind: 'requesting' }
  | { kind: 'recording'; startedAt: number; elapsedMs: number; level: number; heardSpeech: boolean; lastSpeechAt: number | null; maxMs?: number }
  | { kind: 'stopping'; reason: StopReason; startedAt: number; elapsedMs: number; maxMs?: number }
  | { kind: 'recorded'; recording: Recording }
  | { kind: 'error'; code: RecorderErrorCode };

export type RecorderEvent =
  | { type: 'START' }
  | { type: 'GRANTED'; at: number; maxMs?: number }
  | { type: 'DENIED'; code: RecorderErrorCode }
  | { type: 'TICK'; at: number; rms: number }
  | { type: 'STOP'; reason: StopReason }
  | { type: 'DATA_READY'; blob: Blob; mimeType: string; at: number }
  | { type: 'FAILED'; code: RecorderErrorCode }
  | { type: 'RESET' };

/** Pure state machine for one take. Invalid transitions leave the state unchanged. */
export function recorderReducer(state: RecorderState, ev: RecorderEvent): RecorderState {
  switch (ev.type) {
    case 'START':
      return state.kind === 'idle' || state.kind === 'recorded' || state.kind === 'error' ? { kind: 'requesting' } : state;
    case 'GRANTED':
      return state.kind === 'requesting'
        ? { kind: 'recording', startedAt: ev.at, elapsedMs: 0, level: 0, heardSpeech: false, lastSpeechAt: null, maxMs: ev.maxMs }
        : state;
    case 'DENIED':
      return state.kind === 'requesting' ? { kind: 'error', code: ev.code } : state;
    case 'TICK': {
      if (state.kind !== 'recording') return state;
      const speaking = ev.rms >= SPEECH_RMS;
      return {
        ...state,
        elapsedMs: ev.at - state.startedAt,
        level: meterLevel(ev.rms),
        heardSpeech: state.heardSpeech || speaking,
        lastSpeechAt: speaking ? ev.at : state.lastSpeechAt,
      };
    }
    case 'STOP':
      return state.kind === 'recording'
        ? { kind: 'stopping', reason: ev.reason, startedAt: state.startedAt, elapsedMs: state.elapsedMs, maxMs: state.maxMs }
        : state;
    case 'DATA_READY': {
      if (state.kind !== 'stopping') return state;
      const durationMs = Math.min(ev.at - state.startedAt, state.maxMs ?? config.maxRecordingMs);
      if (durationMs < config.minRecordingMs || ev.blob.size === 0) return { kind: 'error', code: 'audio_too_short' };
      return { kind: 'recorded', recording: { blob: ev.blob, mimeType: ev.mimeType, durationMs, stopReason: state.reason } };
    }
    case 'FAILED':
      return state.kind === 'idle' ? state : { kind: 'error', code: ev.code };
    case 'RESET':
      return { kind: 'idle' };
  }
}

/** Should a recording in this state stop now, and why? */
export function autoStopReason(s: RecorderState): StopReason | null {
  if (s.kind !== 'recording') return null;
  if (s.elapsedMs >= (s.maxMs ?? config.maxRecordingMs)) return 'max_duration';
  const now = s.startedAt + s.elapsedMs;
  if (s.heardSpeech && s.lastSpeechAt !== null && now - s.lastSpeechAt >= config.autoStopSilenceMs) return 'silence';
  return null;
}

/** Recording for a few seconds with no speech energy yet: the UI shows a mic hint (never stops). */
export function noSpeechYet(s: RecorderState, thresholdMs = NO_SPEECH_HINT_MS): boolean {
  return s.kind === 'recording' && !s.heardSpeech && s.elapsedMs >= thresholdMs;
}

/** Minimal MediaRecorder surface, so tests can pass a fake. */
export interface MediaRecorderLike {
  readonly mimeType: string;
  state: string;
  start(timeslice?: number): void;
  stop(): void;
  addEventListener(type: 'dataavailable', fn: (e: { data: Blob }) => void): void;
  addEventListener(type: 'stop' | 'error', fn: () => void): void;
}
export interface MediaRecorderCtor {
  new (stream: MediaStream, options?: { mimeType?: string }): MediaRecorderLike;
  isTypeSupported(t: string): boolean;
}

export interface RecorderDeps {
  getUserMedia: ((c: MediaStreamConstraints) => Promise<MediaStream>) | null;
  MediaRecorder: MediaRecorderCtor | null;
  /** Returns an analyser fed by the stream, or null when Web Audio is unavailable. */
  createAnalyser: (stream: MediaStream) => { analyser: AnalyserNode; close: () => void } | null;
  now: () => number;
  setInterval: (fn: () => void, ms: number) => unknown;
  clearInterval: (id: unknown) => void;
  autoStopOnSilence?: boolean;
  /** Recording limit (default `config.maxRecordingMs`; free speech uses 60 s). */
  maxMs?: number;
  /** MediaRecorder timeslice; streaming uses short slices. */
  timesliceMs?: number;
  /** Called with each encoded chunk as it is produced (streaming upload). */
  onChunk?: (chunk: Blob, mimeType: string) => void;
  /**
   * Keep the microphone open between takes (a conversation), so the next take records from the
   * tap instead of waiting for the mic to start. `closeMic()` or `dispose()` releases it.
   */
  keepMicOpen?: boolean;
}

export function browserRecorderDeps(): RecorderDeps {
  const md = typeof navigator !== 'undefined' ? navigator.mediaDevices : undefined;
  return {
    getUserMedia: md?.getUserMedia ? (c) => md.getUserMedia(c) : null,
    MediaRecorder: typeof MediaRecorder !== 'undefined' ? (MediaRecorder as unknown as MediaRecorderCtor) : null,
    createAnalyser: (stream) => {
      const Ctx = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      if (!Ctx) return null;
      const ctx = new Ctx();
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 2048;
      ctx.createMediaStreamSource(stream).connect(analyser);
      return { analyser, close: () => void ctx.close() };
    },
    now: () => performance.now(),
    setInterval: (fn, ms) => window.setInterval(fn, ms),
    clearInterval: (id) => window.clearInterval(id as number),
  };
}

export function micErrorCode(e: unknown): RecorderErrorCode {
  const name = (e as { name?: string } | null)?.name;
  if (name === 'NotAllowedError' || name === 'SecurityError' || name === 'PermissionDeniedError') return 'mic_denied';
  if (name === 'NotFoundError' || name === 'OverconstrainedError' || name === 'DevicesNotFoundError') return 'mic_unavailable';
  return 'recording_failed';
}

const TICK_MS = 50;

/** Drives MediaRecorder through `recorderReducer`. One instance per drill screen. */
export class Recorder {
  private state: RecorderState = { kind: 'idle' };
  private listeners = new Set<(s: RecorderState) => void>();
  private stream: MediaStream | null = null;
  private mr: MediaRecorderLike | null = null;
  private meter: { analyser: AnalyserNode; close: () => void } | null = null;
  private timer: unknown = null;
  private buf: Float32Array<ArrayBuffer> | null = null;
  private readonly deps: RecorderDeps;

  constructor(deps: RecorderDeps) {
    this.deps = deps;
  }

  getState(): RecorderState {
    return this.state;
  }

  get analyser(): AnalyserNode | null {
    return this.meter?.analyser ?? null;
  }

  subscribe(fn: (s: RecorderState) => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private dispatch(ev: RecorderEvent) {
    const next = recorderReducer(this.state, ev);
    if (next === this.state) return;
    this.state = next;
    for (const fn of this.listeners) fn(next);
  }

  async start(): Promise<void> {
    if (this.state.kind === 'requesting' || this.state.kind === 'recording' || this.state.kind === 'stopping') return;
    this.dispatch({ type: 'START' });
    const { getUserMedia, MediaRecorder: MR } = this.deps;
    if (!getUserMedia || !MR) {
      this.dispatch({ type: 'DENIED', code: 'mic_not_supported' });
      return;
    }
    let stream: MediaStream;
    const warm = this.stream && this.stream.getTracks().some((t) => t.readyState === 'live') ? this.stream : null;
    if (warm) {
      stream = warm;
    } else {
      this.release();
      try {
        stream = await getUserMedia({ audio: { channelCount: 1, echoCancellation: true } });
      } catch (e) {
        this.dispatch({ type: 'DENIED', code: micErrorCode(e) });
        return;
      }
      // reset() may have run while the permission prompt was open
      if (this.getState().kind !== 'requesting') {
        stream.getTracks().forEach((t) => t.stop());
        return;
      }
    }
    this.stream = stream;
    const mimeType = pickMimeType((t) => MR.isTypeSupported(t));
    let mr: MediaRecorderLike;
    try {
      mr = new MR(stream, mimeType ? { mimeType } : undefined);
    } catch {
      this.release();
      this.dispatch({ type: 'FAILED', code: 'recording_failed' });
      return;
    }
    this.mr = mr;
    const chunks: Blob[] = [];
    mr.addEventListener('dataavailable', (e) => {
      if (e.data && e.data.size > 0) {
        chunks.push(e.data);
        this.deps.onChunk?.(e.data, mr.mimeType || mimeType || e.data.type);
      }
    });
    mr.addEventListener('stop', () => {
      const type = mr.mimeType || mimeType || chunks[0]?.type || 'audio/webm';
      const at = this.deps.now();
      this.release(this.deps.keepMicOpen === true);
      this.dispatch({ type: 'DATA_READY', blob: new Blob(chunks, { type }), mimeType: type, at });
    });
    mr.addEventListener('error', () => {
      this.release();
      this.dispatch({ type: 'FAILED', code: 'recording_failed' });
    });
    this.meter = this.deps.createAnalyser(stream);
    if (this.meter) this.buf = new Float32Array(this.meter.analyser.fftSize);
    try {
      mr.start(this.deps.timesliceMs ?? 250);
    } catch {
      this.release();
      this.dispatch({ type: 'FAILED', code: 'recording_failed' });
      return;
    }
    this.dispatch({ type: 'GRANTED', at: this.deps.now(), maxMs: this.deps.maxMs });
    this.timer = this.deps.setInterval(() => this.tick(), TICK_MS);
  }

  private tick() {
    let r = 0;
    if (this.meter && this.buf) {
      this.meter.analyser.getFloatTimeDomainData(this.buf);
      r = rms(this.buf);
    }
    this.dispatch({ type: 'TICK', at: this.deps.now(), rms: r });
    const reason = autoStopReason(this.state);
    if (reason === 'max_duration' || (reason === 'silence' && this.deps.autoStopOnSilence !== false)) this.stop(reason);
  }

  stop(reason: StopReason = 'user'): void {
    if (this.state.kind !== 'recording') return;
    this.stopTimer();
    this.dispatch({ type: 'STOP', reason });
    try {
      if (this.mr && this.mr.state !== 'inactive') this.mr.stop();
    } catch {
      this.release();
      this.dispatch({ type: 'FAILED', code: 'recording_failed' });
    }
  }

  /** Back to idle; a mic kept open between takes (`keepMicOpen`) stays open. */
  reset(): void {
    this.dispose(this.deps.keepMicOpen === true);
    this.dispatch({ type: 'RESET' });
  }

  private stopTimer() {
    if (this.timer !== null) {
      this.deps.clearInterval(this.timer);
      this.timer = null;
    }
  }

  /** Stops the meter and, unless `keepMic`, the microphone. */
  private release(keepMic = false) {
    this.stopTimer();
    if (!keepMic) {
      this.stream?.getTracks().forEach((t) => t.stop());
      this.stream = null;
    }
    this.meter?.close();
    this.meter = null;
    this.buf = null;
  }

  /** Releases a microphone kept open between takes (`keepMicOpen`). No effect during a take. */
  closeMic(): void {
    if (this.state.kind === 'requesting' || this.state.kind === 'recording' || this.state.kind === 'stopping') return;
    this.release();
  }

  /** Stops any take and releases the mic (unless `keepMic`). */
  dispose(keepMic = false): void {
    const mr = this.mr;
    this.mr = null;
    this.release(keepMic);
    try {
      if (mr && mr.state !== 'inactive') mr.stop();
    } catch {
      // already stopped
    }
  }
}
