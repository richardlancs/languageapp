import { useEffect } from 'react';
import { act, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useNavigate } from 'react-router';
import { afterEach, describe, expect, it } from 'vitest';
import { setLocale, translate } from '../i18n/i18n';
import { LOCALE_TAGS } from '../i18n/locales';
import { RouteA11y, ROUTE_TITLES, titleKeyFor } from './RouteA11y';

const holder: { go: (to: string) => void } = { go: () => {} };
function Nav() {
  const n = useNavigate();
  useEffect(() => {
    holder.go = (to) => void n(to);
  }, [n]);
  return null;
}
function Page({ h }: { h: string }) {
  return <h1>{h}</h1>;
}
function Harness({ start = '/onboarding/language' }: { start?: string }) {
  return (
    <MemoryRouter initialEntries={[start]}>
      <RouteA11y />
      <Nav />
      <a href="#x">nav link</a>
      <main id="main" tabIndex={-1}>
        <Routes>
          <Route path="onboarding/language" element={<Page h="Language step" />} />
          <Route path="onboarding/goal" element={<Page h="Goal step" />} />
          <Route path="today" element={<p>no heading</p>} />
        </Routes>
      </main>
    </MemoryRouter>
  );
}

afterEach(async () => {
  await setLocale('en', { persist: false });
});

describe('RouteA11y', () => {
  it('sets a localised document.title per route', async () => {
    render(<Harness />);
    expect(document.title).toBe(`${translate('en', 'onboarding.language.title')} · Clearspeak`);
    act(() => holder.go('/today'));
    expect(document.title).toBe('Today · Clearspeak');
    await act(() => setLocale('ko', { persist: false }));
    expect(document.title).toBe(`${translate('ko', 'nav.today')} · ${translate('ko', 'shell.brand')}`);
  });

  it('moves focus to the new step heading and announces the title', async () => {
    render(<Harness />);
    expect(document.body).toHaveFocus();
    act(() => holder.go('/onboarding/goal'));
    expect(screen.getByRole('heading', { name: 'Goal step' })).toHaveFocus();
    await waitFor(() => expect(screen.getByTestId('route-announcer')).toHaveTextContent(/·\s*Clearspeak/));
  });

  it('falls back to the main landmark when there is no heading', () => {
    render(<Harness />);
    act(() => holder.go('/today'));
    expect(document.getElementById('main')).toHaveFocus();
  });

  it('every route key resolves in every locale', () => {
    for (const tag of LOCALE_TAGS) for (const [, k] of ROUTE_TITLES) expect(translate(tag, k), `${tag} ${k}`).not.toBe(k);
    expect(titleKeyFor('/nope')).toBe('notFound.title');
    expect(titleKeyFor('/legal/privacy')).toBe('legal.privacy');
    expect(titleKeyFor('/practice/abc')).toBe('title.drill');
  });
});
