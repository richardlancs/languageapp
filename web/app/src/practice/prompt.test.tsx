import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { Item } from '../api/types';
import { Prompt } from './Drill';

const item = (type: string, text: string) =>
  ({ id: 'x', content_id: 'c', type, text, phones: '', phones_uk: '', skills: [], primary_skill: null, level: 'A2', l1_tags: [], reference_audio: [], words: [], meta: {} }) as unknown as Item;

describe('Prompt', () => {
  it('tells the learner to say both words of a pair, then shows the recorder under it', () => {
    render(<Prompt item={item('minimal_pair', 'bale / bay')} accent="us" onAccent={() => undefined} headingId="h" recorder={<button type="button">Record</button>} />);
    const text = screen.getByText('Say both words, one after the other');
    const record = screen.getByRole('button', { name: 'Record' });
    expect(text.compareDocumentPosition(record) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // Record comes before Listen / Show sounds.
    expect(record.compareDocumentPosition(screen.getByRole('button', { name: 'Show sounds' })) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
  it('has no pair instruction for other kinds', () => {
    render(<Prompt item={item('sentence', 'There was a lot of traffic.')} accent="us" onAccent={() => undefined} headingId="h" />);
    expect(screen.queryByText('Say both words, one after the other')).toBeNull();
  });
});
