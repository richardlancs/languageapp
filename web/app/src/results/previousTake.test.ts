import { beforeEach, describe, expect, it } from 'vitest';
import type { ScoringResult } from '../api/types';
import { change, rememberTake } from './previousTake';

function result(score: number, errors: (null | 'substitution')[]): ScoringResult {
  return {
    overall_0_100: score,
    words: [
      {
        text: 'think',
        start_ms: 0,
        end_ms: 400,
        phones: errors.map((error, i) => ({ expected: `P${i}`, recognized: null, error, score_0_100: 50, confidence: 0.99, start_ms: i * 100, end_ms: i * 100 + 100 })),
      },
    ],
  } as unknown as ScoringResult;
}

describe('previous take', () => {
  beforeEach(() => sessionStorage.clear());

  it('has no previous take the first time, then returns the earlier one', () => {
    expect(rememberTake('item-1', 'a1', result(40, ['substitution', null]))).toBeNull();
    const prev = rememberTake('item-1', 'a2', result(70, [null, null]));
    expect(prev?.score).toBe(40);
    expect(prev?.verdicts[0]).toEqual(['miss', 'good']);
  });

  it('re-opening the same attempt gives the same comparison', () => {
    rememberTake('item-1', 'a1', result(40, ['substitution']));
    rememberTake('item-1', 'a2', result(70, [null]));
    expect(rememberTake('item-1', 'a2', result(70, [null]))?.score).toBe(40);
  });

  it('only known verdicts that moved count as a change', () => {
    expect(change('miss', 'good')).toBe('better');
    expect(change('good', 'close')).toBe('worse');
    expect(change('good', 'good')).toBeNull();
    expect(change('unsure', 'good')).toBeNull();
    expect(change(undefined, 'good')).toBeNull();
  });
});
