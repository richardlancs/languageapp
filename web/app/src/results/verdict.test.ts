import { describe, expect, it } from 'vitest';
import { ALL_NATIVE, RESULT, STRONG_ACCENT, TIPS, withCheck } from '../test/fixtures';
import { drillPassed, firstWordToOpen, phoneDetail, phoneVerdict, retryKind, sortTips, summarize, wordVerdict } from './verdict';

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
    expect(phoneDetail(think.phones[0])).toBe('said /s/');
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
    expect(s.lead).toBe('4 of 7 sounds were clear. 3 sounds to work on. 1 sound was not judged.');
  });
  it('opens the first word with a problem', () => {
    expect(firstWordToOpen(RESULT)).toBe(0);
  });
  it('sorts tips major first, stable within a severity', () => {
    expect(sortTips(TIPS).map((t) => t.severity)).toEqual(['major', 'minor', 'info']);
  });
});

describe('three-level verdicts (Phase 5A)', () => {
  const base = think.phones[1];
  it.each([
    ['native', null, 'good'],
    ['accented', null, 'close'],
    ['wrong', 'substitution', 'miss'],
    ['wrong', 'insertion', 'miss'],
    ['wrong', 'deletion', 'missing'],
    ['unjudged', null, 'unsure'],
  ] as const)('level %s (error %s) is %s, whatever the confidence', (level, error, verdict) => {
    expect(phoneVerdict({ ...base, level, error, confidence: 0.1 })).toBe(verdict);
  });
  it('prefers the level over the error', () => {
    expect(phoneVerdict({ ...base, level: 'accented', error: 'substitution', confidence: 0.9 })).toBe('close');
  });
  it('falls back to the error when the level is null (pre-5A results)', () => {
    expect(phoneVerdict({ ...base, level: null, error: 'distortion' })).toBe('close');
    expect(phoneVerdict({ ...base, level: null, error: 'substitution', confidence: 0.2 })).toBe('unsure');
    expect(phoneVerdict({ ...base, level: null, error: 'deletion' })).toBe('missing');
  });
  it('says what was heard and uses the long close wording', () => {
    expect(STRONG_ACCENT.words[0].phones.map((p) => phoneVerdict(p))).toEqual(['miss', 'close', 'good', 'missing']);
    expect(STRONG_ACCENT.words[1].phones.map((p) => phoneVerdict(p))).toEqual(['good', 'close', 'unsure', 'good']);
  });
});

describe('headline rule', () => {
  const unsureAll = (r: typeof ALL_NATIVE, count: number) => {
    let n = 0;
    return { ...r, words: r.words.map((w) => ({ ...w, phones: w.phones.map((p) => (n++ < count ? { ...p, level: 'unjudged' as const } : p)) })) };
  };
  it('says all clear when every sound is good', () => {
    expect(summarize(ALL_NATIVE).headline).toBe('Great! Every sound was clear.');
  });
  it('never says all clear when more than 10% were not judged, and says how many', () => {
    const s = summarize(unsureAll(ALL_NATIVE, 2)); // 2 of 8 = 25%
    expect(s.headline).toBe('Nice! The sounds we could judge were clear, but 2 sounds were not judged.');
    expect(s.lead).toContain('2 sounds were not judged.');
  });
  it('allows at most 10% not judged (one of ten)', () => {
    const ten = { ...ALL_NATIVE, words: [{ ...ALL_NATIVE.words[0], phones: [...ALL_NATIVE.words[0].phones, ...ALL_NATIVE.words[1].phones, ...ALL_NATIVE.words[0].phones.slice(0, 2)] }] };
    expect(ten.words[0].phones).toHaveLength(10);
    expect(summarize(unsureAll(ten, 1)).headline).toBe('Great! Every sound was clear.');
    expect(summarize(unsureAll(ten, 2)).headline).toContain('were not judged');
  });
  it('is not all clear when a sound is close or wrong', () => {
    expect(summarize(STRONG_ACCENT)).toMatchObject({ clear: 3, judged: 7, toWorkOn: 4, unsure: 1 });
    expect(summarize(STRONG_ACCENT).headline).toBe('Good effort! Let’s work on a few sounds.');
  });
});

describe('headline never contradicts the score (FIX-007)', () => {
  const scored = (r: typeof ALL_NATIVE, score: number) => ({ ...r, overall_0_100: score });
  it.each([58, 79])('every sound clear but score %i: not "Great!", not "Nice!", says to smooth it', (score) => {
    const s = summarize(scored(ALL_NATIVE, score));
    expect(s.headline).toBe('Your sounds were clear. Now let’s make the whole sentence smoother.');
    expect(s.headline).not.toMatch(/Great|Nice/);
  });
  it('most sounds clear but score under 60: "Good effort", not "Nice!"', () => {
    expect(summarize(scored(RESULT, 40)).headline).toBe('Good effort! Let’s work on a few sounds.');
    expect(summarize(scored(RESULT, 52)).headline).not.toMatch(/Nice|Great/);
  });
  it('keeps "Nice!" for a decent score with most sounds clear', () => {
    expect(summarize(scored(RESULT, 62)).headline).toBe('Nice! Most sounds were clear.');
  });
  it('says the sounds could not be judged when fewer than half were judged', () => {
    let n = 0;
    const mostlyUnjudged = { ...ALL_NATIVE, words: ALL_NATIVE.words.map((w) => ({ ...w, phones: w.phones.map((p) => (n++ < 5 ? { ...p, level: 'unjudged' as const } : p)) })) };
    expect(summarize(scored(mostlyUnjudged, 70)).headline).toBe('Thanks! We could not judge these sounds clearly.');
  });
  it('"Great!" needs a good score', () => {
    expect(summarize(scored(ALL_NATIVE, 90)).headline).toBe('Great! Every sound was clear.');
  });
});

describe('utterance check', () => {
  it.each([
    ['matched', null],
    ['partial', 'partial'],
    ['off_target', 'off_target'],
    ['no_speech', 'no_speech'],
  ] as const)('%s -> retry %s', (status, kind) => {
    expect(retryKind(withCheck(STRONG_ACCENT, status))).toBe(kind);
  });
  it('treats a missing check (pre-5A) as matched', () => {
    expect(retryKind(RESULT)).toBeNull();
  });
});

describe('drill passed state', () => {
  it('needs no miss or missing sound', () => {
    expect(drillPassed(ALL_NATIVE)).toBe(true);
    expect(drillPassed(STRONG_ACCENT)).toBe(false);
    expect(drillPassed(RESULT)).toBe(false);
  });
  it('allows close and not-judged sounds', () => {
    const closeOnly = { ...ALL_NATIVE, words: [{ ...ALL_NATIVE.words[0], phones: [{ ...ALL_NATIVE.words[0].phones[0], level: 'accented' as const }, { ...ALL_NATIVE.words[0].phones[1], level: 'unjudged' as const }] }] };
    expect(drillPassed(closeOnly)).toBe(true);
  });
  it('is never passed for an off-target take', () => {
    expect(drillPassed(withCheck(ALL_NATIVE, 'off_target'))).toBe(false);
  });
});
