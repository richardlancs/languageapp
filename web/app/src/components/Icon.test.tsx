import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Icon } from './Icon';

const SRC = join(__dirname, '..');

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) return sourceFiles(p);
    return /\.(ts|tsx)$/.test(name) && !/\.test\.tsx?$/.test(name) ? [p] : [];
  });
}

// Emoji, and the text glyphs the app used to draw icons with. A plain "→" between two numbers
// is text, not an icon, so arrows are allowed outside these.
const ICON_GLYPHS = /[\p{Extended_Pictographic}▶▲●■✓✗✕↔↗↘↺⬆]/u;

describe('Icon', () => {
  it('renders a decorative svg', () => {
    const { container } = render(<Icon name="play" />);
    const svg = container.querySelector('svg');
    expect(svg).toHaveAttribute('aria-hidden', 'true');
    expect(svg).toHaveAttribute('data-icon', 'play');
    expect(svg).toHaveClass('icon');
  });

  it('is the only way the app draws icons: no emoji or glyph icons in source', () => {
    const offenders = sourceFiles(SRC).flatMap((file) =>
      readFileSync(file, 'utf8')
        .split('\n')
        .map((line, i) => ({ line, n: i + 1 }))
        .filter(({ line }) => ICON_GLYPHS.test(line))
        .map(({ line, n }) => `${relative(SRC, file)}:${n}: ${line.trim()}`),
    );
    expect(offenders).toEqual([]);
  });
});
