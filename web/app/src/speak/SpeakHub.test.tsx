import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import { SpeakHub } from './SpeakHub';

const item = (i: number, task: string) => ({ id: `id-${task}-${i}`, content_id: `pr-${i}`, kind: 'prompt', text: `${task} prompt ${i}`, level: 'A2', meta: { task } });
const PROMPTS = [
  ...Array.from({ length: 6 }, (_, i) => item(i, 'open_question')),
  ...Array.from({ length: 2 }, (_, i) => item(i, 'interview_answer')),
];
const SCENARIO = { id: 's1', title: 'Job interview', description: 'd', learner_role: 'Candidate', partner_role: 'Manager', level: 'B1', max_learner_turns: 10 };

vi.mock('../api/client', () => ({
  api: { GET: (path: string) => Promise.resolve(path === '/v1/scenarios' ? { scenarios: [SCENARIO] } : { items: PROMPTS }), POST: vi.fn() },
  call: (p: Promise<unknown>) => p,
  toApiError: () => ({ code: 'internal' }),
}));

describe('Speak hub (FIX-019)', () => {
  it('lists conversations first, then prompts by category with Show more', async () => {
    render(
      <MemoryRouter>
        <SpeakHub />
      </MemoryRouter>,
    );
    const headings = (await screen.findAllByRole('heading', { level: 2 })).map((h) => h.textContent);
    expect(headings).toEqual(['Have a conversation', 'Describe or answer']);
    const everyday = await screen.findByRole('region', { name: 'Everyday questions' });
    expect(within(everyday).getAllByRole('link')).toHaveLength(4);
    await userEvent.click(within(everyday).getByRole('button', { name: 'Show more (2)' }));
    expect(within(everyday).getAllByRole('link')).toHaveLength(6);
    const interview = screen.getByRole('region', { name: 'Interview questions' });
    expect(within(interview).queryByRole('button')).toBeNull();
    // the old blanket label is gone from open questions
    expect(screen.queryByText('Interview question')).toBeNull();
  });
});
