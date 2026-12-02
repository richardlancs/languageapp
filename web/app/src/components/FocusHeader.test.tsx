import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import { FocusHeader } from './FocusHeader';
import { FocusNotFound, isMissing } from './FocusNotFound';

describe('FocusHeader', () => {
  it('leaves at once when nothing would be lost (button and Escape)', async () => {
    const onLeave = vi.fn();
    render(<FocusHeader onLeave={onLeave} />);
    await userEvent.click(screen.getByRole('button', { name: 'Leave' }));
    expect(onLeave).toHaveBeenCalledTimes(1);
    await userEvent.keyboard('{Escape}');
    expect(onLeave).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('asks first when progress would be lost; Escape or Keep going stays', async () => {
    const onLeave = vi.fn();
    render(<FocusHeader onLeave={onLeave} confirm="Your recording will be discarded." />);
    await userEvent.click(screen.getByRole('button', { name: 'Leave' }));
    const dialog = screen.getByRole('alertdialog', { name: 'Leave now?' });
    expect(dialog).toHaveTextContent('Your recording will be discarded.');
    expect(onLeave).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Keep going' })).toHaveFocus();
    await userEvent.keyboard('{Escape}');
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(onLeave).not.toHaveBeenCalled();
    // Escape again asks again; confirming leaves.
    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByRole('button', { name: 'Leave anyway' }));
    expect(onLeave).toHaveBeenCalledTimes(1);
  });

  it('does nothing while busy', async () => {
    const onLeave = vi.fn();
    render(<FocusHeader onLeave={onLeave} busy />);
    await userEvent.keyboard('{Escape}');
    expect(onLeave).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Leave' })).toBeDisabled();
  });
});

describe('FocusNotFound', () => {
  it('names the missing thing and links back', () => {
    render(
      <MemoryRouter>
        <FocusNotFound title="This session doesn't exist" linkLabel="Back to Today" to="/today" />
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { name: "This session doesn't exist" })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to Today' })).toHaveAttribute('href', '/today');
  });

  it('treats unknown and malformed ids the same', () => {
    expect(isMissing({ status: 404, code: 'not_found' })).toBe(true);
    expect(isMissing({ status: 400, code: 'bad_request' })).toBe(true);
    expect(isMissing({ status: 500, code: 'internal' })).toBe(false);
  });
});
