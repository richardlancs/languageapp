import { describe, expect, it } from 'vitest';
import { score, search, skillKeywords, type Entry } from './palette';

const E = (id: string, label: string, group: Entry['group'] = 'pages', keywords?: string): Entry => ({ id, label, group, keywords, to: `/${id}` });

describe('palette search', () => {
  it('ranks a prefix above a word start above a substring above fuzzy', () => {
    expect(score('th', 'TH sounds')).toBeGreaterThan(score('th', 'Word stress and rhythm'));
    expect(score('stress', 'Word stress and rhythm')).toBeGreaterThan(score('tres', 'Word stress and rhythm'));
    expect(score('wsr', 'Word stress and rhythm')).toBeGreaterThan(0);
    expect(score('xyz', 'Today')).toBe(0);
  });
  it('ignores case and accents', () => {
    expect(score('tieng', 'Tiếng Việt')).toBeGreaterThan(0);
  });
  it('finds entries by keyword and hides drills until the learner types', () => {
    const entries = [E('today', 'Today'), E('progress', 'Progress', 'pages', 'stats streak'), E('d1', 'think / sink', 'drills')];
    expect(search(entries, '').map((e) => e.id)).toEqual(['today', 'progress']);
    expect(search(entries, 'streak').map((e) => e.id)).toEqual(['progress']);
    expect(search(entries, 'sink').map((e) => e.id)).toEqual(['d1']);
  });
});

describe('palette search, review fixes', () => {
  it('keeps each group together', () => {
    const entries = [
      { id: 'c1', group: 'courses' as const, label: 'TH sounds', to: '/a' },
      { id: 's1', group: 'settings' as const, label: 'Theme: light', to: '/b' },
      { id: 'c2', group: 'courses' as const, label: 'Think and sink', to: '/c' },
    ];
    expect(search(entries, 'th').map((e) => e.group)).toEqual(['courses', 'courses', 'settings']);
  });
  it('does not fuzzy-match two-letter queries', () => {
    expect(score('th', 'Use the light theme')).toBeGreaterThan(0); // word start
    expect(score('tl', 'Use the light theme')).toBe(0);
  });
  it('keeps Devanagari vowel signs', () => {
    expect(score('कि', 'का')).toBe(0);
  });
  it('maps skill phones to IPA', () => {
    expect(skillKeywords('contrast:TH-S')).toContain('θ');
    expect(skillKeywords('phone:R@onset')).toContain('ɹ');
  });
});

describe('palette folding', () => {
  it('treats a no-break space like a space and ignores Latin accents', () => {
    expect(score('th sounds', 'TH sounds')).toBeGreaterThan(900);
    expect(score('tieng', 'Tiếng Việt')).toBeGreaterThan(0);
  });
});
