import { describe, expect, it } from 'vitest';
import type { Item } from '../api/types';
import { drillFocusLabel, phonesHint, skillLabel } from './kinds';

const base = {
  id: 'x', content_id: 'c', text: 'think / sink', phones: 'TH IH1 NG K S IH1 NG K', phones_uk: '', skills: [], primary_skill: null,
  level: 'A2', l1_tags: [], reference_audio: [], meta: { target_phonemes: [], contrast: null, uk_needs_review: false },
} as const;

describe('phonesHint', () => {
  it('uses per-word phones and the target accent', () => {
    const item = {
      ...base,
      type: 'sentence',
      text: 'the car',
      words: [
        { word: 'the', us: ['DH', 'AH0'], uk: ['DH', 'AH0'] },
        { word: 'car', us: ['K', 'AA1', 'R'], uk: ['K', 'AA1'] },
      ],
    } as unknown as Item;
    expect(phonesHint(item, 'us')).toBe('DH AH · K AA R');
    expect(phonesHint(item, 'uk')).toBe('DH AH · K AA');
  });
  it('separates minimal-pair halves with a slash, and falls back to item.phones', () => {
    const pair = { ...base, type: 'minimal_pair', words: [{ word: 'think', us: ['TH', 'IH1', 'NG', 'K'], uk: [] }, { word: 'sink', us: ['S', 'IH1', 'NG', 'K'], uk: [] }] } as unknown as Item;
    expect(phonesHint(pair, 'uk')).toBe('TH IH NG K / S IH NG K');
    expect(phonesHint({ ...base, type: 'word', words: [] } as unknown as Item, 'us')).toBe('TH IH NG K S IH NG K');
  });
  it('labels skills', () => {
    expect(skillLabel('contrast:TH-S')).toBe('TH vs S');
    expect(skillLabel('phone:L@onset')).toBe('L (onset)');
  });
});

describe('drillFocusLabel', () => {
  it('drops the "(sentence)" the kind label already says', () => {
    expect(drillFocusLabel({ type: 'sentence', primary_skill: 'rhythm:sentence' })).toBe('Rhythm');
    expect(drillFocusLabel({ type: 'word', primary_skill: 'rhythm:sentence' })).toBe('Rhythm (sentence)');
    expect(drillFocusLabel({ type: 'minimal_pair', primary_skill: 'contrast:TH-S' })).toBe('TH vs S');
    expect(drillFocusLabel({ type: 'word', primary_skill: null })).toBeNull();
  });
});
