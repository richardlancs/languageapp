/** Root mean square of a block of samples in [-1, 1]. */
export function rms(samples: Float32Array): number {
  let sum = 0;
  for (let i = 0; i < samples.length; i++) sum += samples[i] * samples[i];
  return samples.length ? Math.sqrt(sum / samples.length) : 0;
}

export function peak(samples: Float32Array): number {
  let p = 0;
  for (let i = 0; i < samples.length; i++) p = Math.max(p, Math.abs(samples[i]));
  return p;
}

/** Map RMS to a 0..1 meter value on a -60..0 dBFS scale. */
export function meterLevel(r: number): number {
  if (r <= 0) return 0;
  const db = 20 * Math.log10(r);
  return Math.max(0, Math.min(1, (db + 60) / 60));
}

/** RMS above this counts as speech (about -34 dBFS). */
export const SPEECH_RMS = 0.02;
/**
 * Default: no speech energy this long after recording starts shows the "we can't hear you yet"
 * hint (recording continues; it is never stopped for this).
 */
export const NO_SPEECH_HINT_MS = 5_000;
/** Peaks at or above this count as clipping. */
export const CLIP_PEAK = 0.99;

export type MicQuality = 'waiting' | 'silent' | 'quiet' | 'noisy' | 'clipping' | 'good';

/**
 * Quality hint from a few seconds of meter samples (one RMS and peak per tick).
 * `noisy`: the quietest tenth of the time is still loud, so there is constant background sound.
 */
export function micQuality(rmsHistory: number[], peakHistory: number[], minSamples = 20): MicQuality {
  if (rmsHistory.length < minSamples) return 'waiting';
  const sorted = [...rmsHistory].sort((a, b) => a - b);
  const floor = sorted[Math.floor(sorted.length * 0.1)];
  const loud = sorted[Math.floor(sorted.length * 0.9)];
  const clippedTicks = peakHistory.filter((p) => p >= CLIP_PEAK).length;
  if (clippedTicks >= 3) return 'clipping';
  if (loud < 0.003) return 'silent';
  if (floor > 0.03) return 'noisy';
  if (loud < SPEECH_RMS) return 'quiet';
  return 'good';
}
