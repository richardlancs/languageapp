/** Padded window around a segment so very short phones are still audible. */
export function sliceWindow(startMs: number, endMs: number, durationMs: number, padMs = 60, minMs = 300) {
  let s = Math.max(0, startMs - padMs);
  let e = Math.min(durationMs, Math.max(endMs, startMs) + padMs);
  if (e - s < minMs) {
    const mid = (s + e) / 2;
    s = Math.max(0, mid - minMs / 2);
    e = Math.min(durationMs, s + minMs);
  }
  return { startS: s / 1000, durationS: Math.max(0, e - s) / 1000 };
}

/** Plays the learner's recording (or a slice of it) and reference audio. One sound at a time. */
export class ClipPlayer {
  private ctx: AudioContext | null = null;
  private buffers = new WeakMap<Blob, Promise<AudioBuffer>>();
  private current: AudioBufferSourceNode | null = null;
  private audioEl: HTMLAudioElement | null = null;

  private context(): AudioContext {
    if (!this.ctx) {
      const Ctx = window.AudioContext ?? (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
      this.ctx = new Ctx();
    }
    return this.ctx;
  }

  private decode(blob: Blob): Promise<AudioBuffer> {
    let p = this.buffers.get(blob);
    if (!p) {
      p = blob.arrayBuffer().then((b) => this.context().decodeAudioData(b));
      this.buffers.set(blob, p);
    }
    return p;
  }

  stop() {
    try {
      this.current?.stop();
    } catch {
      // already ended
    }
    this.current = null;
    if (this.audioEl) {
      this.audioEl.pause();
      this.audioEl = null;
    }
  }

  /** Play [startMs, endMs] of the blob; whole recording when the range is omitted. */
  async playBlob(blob: Blob, range?: { startMs: number; endMs: number }, rate = 1): Promise<void> {
    this.stop();
    const ctx = this.context();
    if (ctx.state === 'suspended') await ctx.resume();
    const buf = await this.decode(blob);
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.playbackRate.value = rate;
    src.connect(ctx.destination);
    this.current = src;
    if (range) {
      const w = sliceWindow(range.startMs, range.endMs, buf.duration * 1000);
      src.start(0, w.startS, w.durationS);
    } else {
      src.start();
    }
    await new Promise<void>((resolve) => (src.onended = () => resolve()));
  }

  async playUrl(url: string, rate = 1): Promise<void> {
    this.stop();
    const el = new Audio(url);
    el.playbackRate = rate;
    el.preservesPitch = true;
    this.audioEl = el;
    await el.play();
    await new Promise<void>((resolve, reject) => {
      el.onended = () => resolve();
      el.onerror = () => reject(new Error('reference audio failed'));
    });
  }

  close() {
    this.stop();
    void this.ctx?.close();
    this.ctx = null;
  }
}

export function stripStress(phones: string): string {
  return phones.replace(/([A-Z]+)[0-2]/g, '$1');
}
