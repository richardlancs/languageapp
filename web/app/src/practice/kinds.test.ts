import { describe, expect, it } from 'vitest';
import type { Item } from '../api/types';
import { skillName } from '../i18n/skillName';
import { drillFocusLabel, phonesHint } from './kinds';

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
    expect(phonesHint(item, 'us')).toBe('ð ʌ · k ɑ r');
    expect(phonesHint(item, 'uk')).toBe('ð ʌ · k ɑ');
  });
  it('separates minimal-pair halves with a slash, and falls back to item.phones', () => {
    const pair = { ...base, type: 'minimal_pair', words: [{ word: 'think', us: ['TH', 'IH1', 'NG', 'K'], uk: [] }, { word: 'sink', us: ['S', 'IH1', 'NG', 'K'], uk: [] }] } as unknown as Item;
    expect(phonesHint(pair, 'uk')).toBe('θ ɪ ŋ k / s ɪ ŋ k');
    expect(phonesHint({ ...base, type: 'word', words: [] } as unknown as Item, 'us')).toBe('θ ɪ ŋ k s ɪ ŋ k');
  });
  it('labels skills', () => {
    expect(skillName('contrast:TH-S')).toBe('TH and S (think / sink)');
    expect(skillName('phone:L@onset')).toBe('Initial L (as in light)');
    expect(skillName('phone:D@coda')).toBe('Final D (as in bed)');
    expect(skillName('phone:AH@unstressed')).toBe('Unstressed vowel (as in about)');
  });
});

describe('drillFocusLabel', () => {
  it('does not repeat the kind label for a rhythm skill', () => {
    expect(drillFocusLabel({ type: 'sentence', primary_skill: 'rhythm:sentence' })).toBeNull();
    expect(drillFocusLabel({ type: 'word', primary_skill: 'rhythm:sentence' })).toBe('Sentence rhythm');
    expect(drillFocusLabel({ type: 'minimal_pair', primary_skill: 'contrast:TH-S' })).toBe('TH and S (think / sink)');
    expect(drillFocusLabel({ type: 'word', primary_skill: null })).toBeNull();
  });
});
