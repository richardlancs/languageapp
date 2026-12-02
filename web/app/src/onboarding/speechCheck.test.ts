import { describe, expect, it } from 'vitest';
import { looksLikeSpeech, peakDominance } from './speechCheck';

const ticks = (n: number, f: (i: number) => number) => Array.from({ length: n }, (_, i) => f(i));

describe('looksLikeSpeech', () => {
  it('rejects a steady beep (constant level, one narrow peak)', () => {
    expect(looksLikeSpeech(ticks(30, () => 0.2), ticks(30, () => 0.95))).toBe(false);
  });
  it('rejects a beep that is switched on and off, because its spectrum stays one narrow peak', () => {
    expect(looksLikeSpeech(ticks(30, (i) => (i % 6 < 3 ? 0.2 : 0.0005)), ticks(30, () => 0.95))).toBe(false);
  });
  it('rejects a steady loud hum without a narrow peak', () => {
    expect(looksLikeSpeech(ticks(30, () => 0.1), ticks(30, () => 0.3))).toBe(false);
  });
  it('accepts syllable-like loudness changes with a spread spectrum', () => {
    const rms = ticks(30, (i) => (i % 5 === 0 ? 0.004 : 0.03 + (i % 3) * 0.02));
    expect(looksLikeSpeech(rms, ticks(30, () => 0.3))).toBe(true);
  });
  it('rejects near silence', () => {
    expect(looksLikeSpeech(ticks(30, () => 0.002), ticks(30, () => 0.2))).toBe(false);
  });
});

describe('peakDominance', () => {
  it('is near 1 for a single tone and low for flat noise', () => {
    const tone = new Float32Array(1024).fill(-120);
    tone[100] = -10;
    tone[99] = -30;
    tone[101] = -30;
    expect(peakDominance(tone, 48000, 2048)).toBeGreaterThan(0.9);
    const flat = new Float32Array(1024).fill(-50);
    expect(peakDominance(flat, 48000, 2048)).toBeLessThan(0.05);
  });
});
