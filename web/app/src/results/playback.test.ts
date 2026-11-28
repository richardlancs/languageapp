import { describe, expect, it } from 'vitest';
import { micQuality } from '../recorder/level';
import { sliceWindow, stripStress } from './playback';

describe('sliceWindow', () => {
  it('pads a segment and keeps it inside the recording', () => {
    expect(sliceWindow(120, 540, 2000)).toEqual({ startS: 0.06, durationS: 0.54 });
    expect(sliceWindow(0, 50, 2000).startS).toBe(0);
  });
  it('makes very short phones at least 300 ms', () => {
    const w = sliceWindow(1000, 1020, 5000);
    expect(w.durationS).toBeCloseTo(0.3);
  });
});

describe('helpers', () => {
  it('strips ARPAbet stress digits', () => {
    expect(stripStress('TH IH1 NG K / S IH1 NG K')).toBe('TH IH NG K / S IH NG K');
  });
  it('classifies mic quality', () => {
    const n = (x: number) => Array(30).fill(x);
    expect(micQuality(n(0.001).slice(0, 5), n(0))).toBe('waiting');
    expect(micQuality(n(0.0005), n(0.001))).toBe('silent');
    expect(micQuality(n(0.01), n(0.05))).toBe('quiet');
    expect(micQuality(n(0.05), n(0.2))).toBe('noisy');
    expect(micQuality([...n(0.001).slice(0, 15), ...n(0.1).slice(0, 15)], n(1))).toBe('clipping');
    expect(micQuality([...n(0.001).slice(0, 15), ...n(0.1).slice(0, 15)], n(0.5))).toBe('good');
  });
});
