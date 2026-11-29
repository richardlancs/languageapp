import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

/** P5-UX-3: every duration in the app's CSS comes from a motion token in web/design/tokens.json. */
const SRC = join(__dirname, '..');

function cssFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) return cssFiles(p);
    return name.endsWith('.css') ? [p] : [];
  });
}

describe('motion tokens', () => {
  it('no hard-coded transition or animation durations outside the tokens', () => {
    const offenders = cssFiles(SRC).flatMap((file) =>
      readFileSync(file, 'utf8')
        .split('\n')
        .map((line, i) => ({ line, n: i + 1 }))
        .filter(({ line }) => /^\s*(transition|animation)[a-z-]*\s*:/.test(line) || /^\s+[a-z-]+\s+\d/.test(line))
        .filter(({ line }) => /(?<![\w.-])(?!0m?s\b)\d*\.?\d+m?s\b/.test(line))
        .map(({ line, n }) => `${relative(SRC, file)}:${n}: ${line.trim()}`),
    );
    expect(offenders).toEqual([]);
  });

  it('reduced motion zeroes every motion duration token', () => {
    const tokens = readFileSync(join(SRC, '../../design/tokens.css'), 'utf8');
    const reduced = tokens.slice(tokens.indexOf('prefers-reduced-motion'));
    for (const name of ['press', 'fast', 'base', 'enter', 'celebrate', 'stagger', 'meter', 'loop', 'stage']) {
      expect(reduced).toContain(`--motion-${name}: 0ms`);
    }
    expect(reduced).toContain('--motion-press-scale: 1');
  });
});
