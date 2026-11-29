import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

/**
 * Palette contrast (WCAG 2.1). Same maths as web/design/tools/check-contrast.mjs, run in the app's
 * test suite so a token change that breaks a pair fails `pnpm test` too.
 */
const SRC = join(__dirname, '..');
const TOKENS = join(SRC, '../../design/tokens.json');

type Pair = [string, string] | [string, string, number] | { fg: string; bg: string; min?: number; use?: string };
interface Tokens {
  color: Record<string, { value: string; note?: string }>;
  contrast_pairs: Pair[];
}
const tokens = JSON.parse(readFileSync(TOKENS, 'utf8')) as Tokens;

function luminance(hex: string): number {
  if (!/^#[0-9a-f]{6}$/i.test(hex)) throw new Error(`not a 6-digit hex colour: ${hex}`);
  const [r, g, b] = [1, 3, 5]
    .map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
    .map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function contrast(a: string, b: string): number {
  const x = luminance(a);
  const y = luminance(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}
const norm = (p: Pair) => (Array.isArray(p) ? { fg: p[0], bg: p[1], min: p[2] ?? 4.5 } : { fg: p.fg, bg: p.bg, min: p.min ?? 4.5 });
const pairs = tokens.contrast_pairs.map(norm);
const value = (name: string) => {
  const t = tokens.color[name];
  if (!t) throw new Error(`unknown colour token: ${name}`);
  return t.value;
};

function files(dir: string, ext: RegExp): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) return files(p, ext);
    return ext.test(name) ? [p] : [];
  });
}

describe('palette contrast', () => {
  it('the formula matches known WCAG values', () => {
    expect(contrast('#000000', '#FFFFFF')).toBeCloseTo(21, 5);
    expect(contrast('#777777', '#FFFFFF')).toBeCloseTo(4.48, 2);
  });

  it('every contrast pair meets its threshold (4.5 text, 3 large text / UI / focus)', () => {
    const failures = pairs
      .map((p) => ({ ...p, ratio: contrast(value(p.fg), value(p.bg)) }))
      .filter((p) => ![4.5, 3].includes(p.min) || p.ratio < p.min)
      .map((p) => `${p.fg} on ${p.bg}: ${p.ratio.toFixed(2)} < ${p.min}`);
    expect(failures).toEqual([]);
  });

  it('covers the core text, button, focus and verdict pairs', () => {
    const has = (fg: string, bg: string, min = 4.5) => pairs.some((p) => p.fg === fg && p.bg === bg && p.min >= min);
    for (const bg of ['bg', 'surface', 'surface-2']) {
      expect(has('text', bg), `text on ${bg}`).toBe(true);
      expect(has('text-muted', bg), `text-muted on ${bg}`).toBe(true);
      expect(has('focus', bg, 3), `focus on ${bg}`).toBe(true);
      expect(has('primary', bg), `primary on ${bg}`).toBe(true);
    }
    expect(has('on-primary', 'primary')).toBe(true);
    expect(has('on-secondary', 'secondary')).toBe(true);
    expect(has('on-accent', 'accent')).toBe(true);
    expect(has('text', 'bg', 3)).toBe(true); // record button ink ring
    for (const v of ['good', 'close', 'miss', 'unsure']) {
      expect(has(`verdict-${v}`, `verdict-${v}-bg`), `verdict-${v}`).toBe(true);
      expect(has(`verdict-${v}`, 'surface'), `verdict-${v} on surface`).toBe(true);
    }
  });

  it('lime accent is never paired as text on a light background', () => {
    const light = Object.keys(tokens.color).filter((n) => luminance(value(n)) > 0.5);
    const bad = pairs.filter((p) => /^accent(-strong|-\d+)?$/.test(p.fg) && light.includes(p.bg));
    expect(bad).toEqual([]);
    // and it really would fail as text: keep it a fill
    expect(contrast(value('accent'), value('bg'))).toBeLessThan(3);
  });

  it('no app stylesheet or component sets text colour to the lime accent', () => {
    const offenders = files(SRC, /\.(css|tsx)$/).flatMap((file) =>
      readFileSync(file, 'utf8')
        .split('\n')
        .map((line, i) => ({ line, n: i + 1 }))
        .filter(({ line }) => /(^|[\s{;])color\s*:\s*['"]?var\(--color-accent(-strong|-\d+)?\)/.test(line))
        .map(({ line, n }) => `${relative(SRC, file)}:${n}: ${line.trim()}`),
    );
    expect(offenders).toEqual([]);
  });

  it('semantic tokens equal the scale step they name', () => {
    const mismatched = Object.entries(tokens.color)
      .map(([name, t]) => ({ name, t, step: /^= ([a-z]+-\d+)/.exec(t.note ?? '')?.[1] }))
      .filter(({ step }) => step)
      .filter(({ t, step }) => tokens.color[step!]?.value !== t.value)
      .map(({ name, step }) => `${name} != ${step}`);
    expect(mismatched).toEqual([]);
  });
});
