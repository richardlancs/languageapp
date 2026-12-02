import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { pickMimeType, uploadTypeFor } from './mime';
import { Recorder, recorderReducer, type MediaRecorderLike, type RecorderDeps, type RecorderState } from './recorder';

/** Fake MediaRecorder: emits one chunk on stop. */
class FakeMediaRecorder implements MediaRecorderLike {
  static supported = new Set(['audio/webm;codecs=opus']);
  static last: FakeMediaRecorder | null = null;
  static isTypeSupported(t: string) {
    return FakeMediaRecorder.supported.has(t);
  }
  state = 'inactive';
  readonly mimeType: string;
  private l: Record<string, ((e: { data: Blob }) => void)[]> = {};
  constructor(_s: MediaStream, opts?: { mimeType?: string }) {
    this.mimeType = opts?.mimeType ?? 'audio/webm';
    FakeMediaRecorder.last = this;
  }
  addEventListener(type: string, fn: (e: { data: Blob }) => void) {
    (this.l[type] ??= []).push(fn);
  }
  start() {
    this.state = 'recording';
  }
  stop() {
    this.state = 'inactive';
    this.l.dataavailable?.forEach((f) => f({ data: new Blob(['audio-bytes'], { type: this.mimeType }) }));
    this.l.stop?.forEach((f) => f({ data: new Blob() }));
  }
  fail() {
    this.l.error?.forEach((f) => f({ data: new Blob() }));
  }
}

const track = { stop: vi.fn() };
const stream = { getTracks: () => [track] } as unknown as MediaStream;

let clock = 0;
let level = 0;
function deps(over: Partial<RecorderDeps> = {}): RecorderDeps {
  const analyser = {
    fftSize: 4,
    getFloatTimeDomainData: (b: Float32Array) => b.fill(level),
  } as unknown as AnalyserNode;
  return {
    getUserMedia: vi.fn().mockResolvedValue(stream),
    MediaRecorder: FakeMediaRecorder,
    createAnalyser: () => ({ analyser, close: vi.fn() }),
    now: () => clock,
    setInterval: (fn, ms) => setInterval(fn, ms),
    clearInterval: (id) => clearInterval(id as ReturnType<typeof setInterval>),
    ...over,
  };
}

/** Advance fake timers and the fake clock together. */
async function advance(ms: number) {
  for (let t = 0; t < ms; t += 50) {
    clock += 50;
    await vi.advanceTimersByTimeAsync(50);
  }
}

beforeEach(() => {
  vi.useFakeTimers();
  clock = 1000;
  level = 0;
  track.stop.mockClear();
});
afterEach(() => vi.useRealTimers());

describe('recorder state machine', () => {
  it('idle -> requesting -> recording -> stopping -> recorded', async () => {
    const r = new Recorder(deps());
    const seen: RecorderState['kind'][] = [];
    r.subscribe((s) => seen.push(s.kind));
    await r.start();
    expect(r.getState().kind).toBe('recording');
    level = 0.1;
    await advance(1000);
    r.stop();
    const s = r.getState();
    expect(s.kind).toBe('recorded');
    if (s.kind !== 'recorded') throw new Error();
    expect(s.recording.mimeType).toBe('audio/webm;codecs=opus');
    expect(s.recording.durationMs).toBe(1000);
    expect(s.recording.stopReason).toBe('user');
    expect(await s.recording.blob.text()).toBe('audio-bytes');
    expect(seen).toEqual(expect.arrayContaining(['requesting', 'recording', 'stopping', 'recorded']));
    expect(track.stop).toHaveBeenCalled();
  });

  it('maps a denied permission to mic_denied', async () => {
    const r = new Recorder(deps({ getUserMedia: vi.fn().mockRejectedValue(Object.assign(new Error('no'), { name: 'NotAllowedError' })) }));
    await r.start();
    expect(r.getState()).toEqual({ kind: 'error', code: 'mic_denied' });
  });

  it('maps a missing device to mic_unavailable, and no API to mic_not_supported', async () => {
    const r = new Recorder(deps({ getUserMedia: vi.fn().mockRejectedValue(Object.assign(new Error(), { name: 'NotFoundError' })) }));
    await r.start();
    expect(r.getState()).toEqual({ kind: 'error', code: 'mic_unavailable' });
    const r2 = new Recorder(deps({ MediaRecorder: null }));
    await r2.start();
    expect(r2.getState()).toEqual({ kind: 'error', code: 'mic_not_supported' });
  });

  it('rejects very short takes as audio_too_short without uploading', async () => {
    const r = new Recorder(deps());
    await r.start();
    await advance(200);
    r.stop();
    expect(r.getState()).toEqual({ kind: 'error', code: 'audio_too_short' });
  });

  it('stops by itself at 30 s', async () => {
    const r = new Recorder(deps({ autoStopOnSilence: false }));
    await r.start();
    await advance(30_100);
    const s = r.getState();
    expect(s.kind).toBe('recorded');
    if (s.kind === 'recorded') {
      expect(s.recording.stopReason).toBe('max_duration');
      expect(s.recording.durationMs).toBe(30_000);
    }
  });

  it('stops after 1.2 s of silence once speech was heard', async () => {
    const r = new Recorder(deps());
    await r.start();
    await advance(2000); // silence before speaking never stops it
    expect(r.getState().kind).toBe('recording');
    level = 0.2;
    await advance(800);
    level = 0;
    await advance(1300);
    const s = r.getState();
    expect(s.kind).toBe('recorded');
    if (s.kind === 'recorded') expect(s.recording.stopReason).toBe('silence');
  });

  it('a MediaRecorder error becomes recording_failed; reset returns to idle', async () => {
    const r = new Recorder(deps());
    await r.start();
    FakeMediaRecorder.last?.fail();
    expect(r.getState()).toEqual({ kind: 'error', code: 'recording_failed' });
    r.reset();
    expect(r.getState()).toEqual({ kind: 'idle' });
  });

  it('keepMicOpen: the next take reuses the open mic; closeMic and dispose release it', async () => {
    const live = { readyState: 'live', stop: vi.fn(() => void (live.readyState = 'ended')) };
    const gum = vi.fn().mockResolvedValue({ getTracks: () => [live] } as unknown as MediaStream);
    const r = new Recorder(deps({ getUserMedia: gum, keepMicOpen: true }));
    await r.start();
    await advance(600);
    r.stop();
    expect(r.getState().kind).toBe('recorded');
    r.reset();
    expect(live.stop).not.toHaveBeenCalled();
    // The second take starts at once, without asking for the mic again.
    void r.start();
    expect(r.getState().kind).toBe('recording');
    expect(gum).toHaveBeenCalledTimes(1);
    await advance(600);
    r.stop();
    r.closeMic();
    expect(live.stop).toHaveBeenCalledTimes(1);
    // After release the next take asks for the mic again; dispose releases it for good.
    live.readyState = 'live';
    await r.start();
    expect(gum).toHaveBeenCalledTimes(2);
    r.dispose();
    expect(live.stop).toHaveBeenCalledTimes(2);
  });

  it('closeMic does nothing during a take', async () => {
    const live = { readyState: 'live', stop: vi.fn() };
    const r = new Recorder(deps({ getUserMedia: vi.fn().mockResolvedValue({ getTracks: () => [live] }), keepMicOpen: true }));
    await r.start();
    r.closeMic();
    expect(live.stop).not.toHaveBeenCalled();
    expect(r.getState().kind).toBe('recording');
  });

  it('without keepMicOpen every take opens and releases the mic', async () => {
    const gum = vi.fn().mockResolvedValue(stream);
    const r = new Recorder(deps({ getUserMedia: gum }));
    await r.start();
    await advance(600);
    r.stop();
    expect(track.stop).toHaveBeenCalledTimes(1);
    r.reset();
    await r.start();
    expect(gum).toHaveBeenCalledTimes(2);
  });

  it('ignores invalid transitions', () => {
    const idle: RecorderState = { kind: 'idle' };
    expect(recorderReducer(idle, { type: 'STOP', reason: 'user' })).toBe(idle);
    expect(recorderReducer(idle, { type: 'GRANTED', at: 0 })).toBe(idle);
    const req: RecorderState = { kind: 'requesting' };
    expect(recorderReducer(req, { type: 'START' })).toBe(req);
  });
});

describe('mime types', () => {
  it('prefers webm/opus, then mp4 (Safari), then ogg', () => {
    expect(pickMimeType((t) => t === 'audio/webm;codecs=opus' || t === 'audio/mp4')).toBe('audio/webm;codecs=opus');
    expect(pickMimeType((t) => t === 'audio/mp4')).toBe('audio/mp4');
    expect(pickMimeType((t) => t === 'audio/ogg;codecs=opus')).toBe('audio/ogg;codecs=opus');
    expect(pickMimeType(() => false)).toBe('');
    expect(
      pickMimeType(() => {
        throw new Error();
      }),
    ).toBe('');
  });
  it('maps recorded types to accepted upload types (Safari mp4 is accepted as is)', () => {
    expect(uploadTypeFor('audio/webm;codecs=opus')).toBe('audio/webm');
    expect(uploadTypeFor('audio/ogg; codecs=opus')).toBe('audio/ogg');
    expect(uploadTypeFor('audio/mp4')).toBe('audio/mp4');
    expect(uploadTypeFor('audio/mpeg')).toBeNull();
  });
});
