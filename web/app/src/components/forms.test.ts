import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

/** P5-UX-7: every text-like input says what it is, so browsers and password managers can fill it. */
const SRC = join(__dirname, '..');

function tsxFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) return tsxFiles(p);
    return name.endsWith('.tsx') && !name.includes('.test.') ? [p] : [];
  });
}

describe('forms', () => {
  it('every text-like <input> has an autoComplete value', () => {
    const missing: string[] = [];
    for (const file of tsxFiles(SRC)) {
      const src = readFileSync(file, 'utf8');
      for (const m of src.matchAll(/<input\b([\s\S]*?)\/>/g)) {
        const attrs = m[1];
        if (/type="(checkbox|radio|hidden|file|range)"/.test(attrs)) continue;
        if (!/autoComplete=/.test(attrs)) missing.push(`${relative(SRC, file)}:${src.slice(0, m.index).split('\n').length}`);
      }
    }
    expect(missing).toEqual([]);
  });
});
