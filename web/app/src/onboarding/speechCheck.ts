/**
 * A cheap "is this a voice?" test for the mic check, so a beep tone or a steady hum does not pass.
 * It needs no model: speech changes loudness from one syllable to the next and spreads its energy
 * over many frequencies, while a beep is steady and sits in one narrow band.
 */

/** Share of the 100-4000 Hz energy held by the strongest spectral peak (the peak bin and its two neighbours). 1 = a pure tone. */
export function peakDominance(freqDb: Float32Array, sampleRate: number, fftSize: number): number {
  const binHz = sampleRate / fftSize;
  const lo = Math.max(1, Math.floor(100 / binHz));
  const hi = Math.min(freqDb.length - 1, Math.ceil(4000 / binHz));
  const power: number[] = [];
  let total = 0;
  for (let i = lo; i <= hi; i++) {
    const p = Number.isFinite(freqDb[i]) ? 10 ** (freqDb[i] / 10) : 0;
    power.push(p);
    total += p;
  }
  if (total <= 0) return 0;
  let best = 0;
  for (let i = 0; i < power.length; i++) best = Math.max(best, (power[i - 1] ?? 0) + power[i] + (power[i + 1] ?? 0));
  return best / total;
}

const VOICED_RMS = 0.01;
const MIN_VOICED_TICKS = 5;
/** Speech varies by at least this many dB between its quiet and loud moments. */
const MIN_SWING_DB = 8;
/** A median peak share above this is a tone, not a voice. */
const MAX_DOMINANCE = 0.8;

const median = (a: number[]) => [...a].sort((x, y) => x - y)[Math.floor(a.length / 2)];

/**
 * `rmsHistory` and `dominanceHistory` hold one value per 100 ms tick, in step.
 * True when there is enough sound, its loudness rises and falls like syllables, and the energy is not one narrow tone.
 */
export function looksLikeSpeech(rmsHistory: number[], dominanceHistory: number[]): boolean {
  const voiced: number[] = [];
  const voicedDominance: number[] = [];
  rmsHistory.forEach((r, i) => {
    if (r >= VOICED_RMS) {
      voiced.push(r);
      voicedDominance.push(dominanceHistory[i] ?? 0);
    }
  });
  if (voiced.length < MIN_VOICED_TICKS) return false;
  if (median(voicedDominance) > MAX_DOMINANCE) return false;
  const db = rmsHistory.filter((r) => r > 0.0005).map((r) => 20 * Math.log10(r)).sort((a, b) => a - b);
  const swing = db[Math.floor(db.length * 0.9)] - db[Math.floor(db.length * 0.1)];
  return swing >= MIN_SWING_DB;
}
