import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import { secondsLeft, SessionProgress, timeLeftText, WhyChip } from './parts';
import { PlacementResultView } from './Placement';
import { formatDuration, SummaryView } from './SessionSummaryPage';
import { streakText } from './Today';

describe('session parts', () => {
  it('counts down from the server elapsed time', () => {
    expect(secondsLeft(600, 120, 1_000, 31_000)).toBe(450);
    expect(secondsLeft(600, 590, 0, 60_000)).toBe(0);
    expect(timeLeftText(600)).toBe('about 10 minutes left');
    expect(timeLeftText(61)).toBe('about 2 minutes left');
    expect(timeLeftText(30)).toBe('under a minute left');
    expect(timeLeftText(0)).toBe("time's up after this one");
  });

  it('shows the why-this chip with an icon and a text label', () => {
    render(<WhyChip choice={{ reason: 'review', skill_id: 'contrast:L-R' }} />);
    const chip = screen.getByText('L and R (light / right) is due today.').closest('p')!;
    expect(chip).toHaveTextContent('Review: L and R (light / right) is due today.');
  });

  it('exposes session progress as a labelled progressbar', () => {
    render(<SessionProgress step={4} target={20} left={330} budget={600} />);
    const bar = screen.getByRole('progressbar', { name: 'Session progress' });
    expect(bar).toHaveAttribute('aria-valuenow', '45');
    expect(bar).toHaveAttribute('aria-valuetext', '4 of 20 · about 6 minutes left');
  });

  it('words the streak', () => {
    expect(streakText({ current_days: 0, best_days: 3, practiced_today: false, timezone: 'UTC' })).toMatch(/start one/);
    expect(streakText({ current_days: 6, best_days: 9, practiced_today: false, timezone: 'UTC' })).toBe('6-day streak. Practice today to keep it going.');
  });
});

describe('PlacementResultView', () => {
  it('lists the top 3 focus sounds in order and starts a session', async () => {
    const onStart = vi.fn();
    render(
      <MemoryRouter>
        <PlacementResultView
          result={{ focus_skills: ['contrast:L-R', 'phone:TH', 'stress:lexical'], level_estimate: 'B1', items_answered: 14, converged: true }}
          onStart={onStart}
          starting={false}
        />
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { name: 'Your top 3 focus sounds' })).toHaveFocus();
    const items = within(screen.getByRole('list', { name: 'Focus sounds, most important first' })).getAllByRole('listitem');
    expect(items.map((i) => i.textContent)).toEqual(['1L and R (light / right)', '2TH (as in think)', '3Word stress']);
    expect(screen.getByText('B1')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: "Start today's session" }));
    expect(onStart).toHaveBeenCalled();
  });
});

describe('SummaryView', () => {
  it('summarises recordings, time, score, streak and mastery changes in words', () => {
    render(
      <MemoryRouter>
        <SummaryView
          summary={{
            session_id: 's',
            kind: 'practice',
            items_completed: 18,
            duration_s: 604,
            average_overall_0_100: 74,
            skills_practiced: ['contrast:L-R', 'phone:TH'],
            mastery_changes: [
              { skill_id: 'contrast:L-R', p_before: 0.31, p_after: 0.42 },
              { skill_id: 'phone:TH', p_before: 0.5, p_after: 0.5 },
            ],
          }}
          streak={{ current_days: 4, best_days: 9, practiced_today: true, timezone: 'UTC' }}
        />
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Session complete');
    expect(screen.getByText('You got stronger on one sound today.')).toBeInTheDocument();
    expect(formatDuration(604)).toBe('10 min 4 s');
    expect(screen.getByText('10 min 4 s')).toBeInTheDocument();
    const rows = within(screen.getByRole('list', { name: 'Mastery changes' })).getAllByRole('listitem');
    expect(rows[0]).toHaveTextContent('L and R (light / right)31% → 42% up 11');
    expect(rows[0].querySelector('svg[data-icon]')).toHaveAttribute('data-icon', 'trend-up');
    expect(rows[1]).toHaveTextContent('no change');
  });
});
