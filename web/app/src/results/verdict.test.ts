import { describe, expect, it } from 'vitest';
import { RESULT, TIPS } from '../test/fixtures';
import { firstWordToOpen, phoneDetail, phoneVerdict, sortTips, summarize, wordVerdict } from './verdict';

const [think, sink] = RESULT.words;

describe('phoneVerdict', () => {
  it('maps errors to verdicts', () => {
    expect(think.phones.map((p) => phoneVerdict(p))).toEqual(['miss', 'good', 'good', 'missing']);
    expect(sink.phones.map((p) => phoneVerdict(p))).toEqual(['good', 'close', 'unsure', 'good']);
  });
  it('shows no verdict below the confidence threshold, whatever the error', () => {
    expect(phoneVerdict({ ...think.phones[0], confidence: 0.2 })).toBe('unsure');
    expect(phoneVerdict({ ...think.phones[0], confidence: 0.2 }, 0.1)).toBe('miss');
  });
  it('treats insertion as a different sound', () => {
    const p = { ...think.phones[1], error: 'insertion' as const };
    expect(phoneVerdict(p)).toBe('miss');
    expect(phoneDetail(p)).toBe('extra sound');
  });
  it('says what was heard for substitutions', () => {
    expect(phoneDetail(think.phones[0])).toBe('said S');
    expect(phoneDetail(think.phones[3])).toBe('not heard');
    expect(phoneDetail(sink.phones[2])).toBe('unsure');
  });
});

describe('word and summary', () => {
  it('a word shows its worst confident verdict', () => {
    expect(wordVerdict(think)).toBe('miss');
    expect(wordVerdict(sink)).toBe('close');
    expect(wordVerdict({ ...sink, phones: sink.phones.map((p) => ({ ...p, confidence: 0.1 })) })).toBe('unsure');
  });
  it('leads with what went well and ignores unsure phones', () => {
    const s = summarize(RESULT);
    expect(s).toMatchObject({ clear: 4, judged: 7, toWorkOn: 3 });
    expect(s.headline).toBe('Nice! Most sounds were clear.');
    expect(s.lead).toBe('4 of 7 sounds were clear. 3 sounds to work on.');
  });
  it('opens the first word with a problem', () => {
    expect(firstWordToOpen(RESULT)).toBe(0);
  });
  it('sorts tips major first, stable within a severity', () => {
    expect(sortTips(TIPS).map((t) => t.severity)).toEqual(['major', 'minor', 'info']);
  });
});
