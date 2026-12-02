import { render, screen, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Legal } from '../components/Legal';
import { setLocale } from '../i18n/i18n';
import { LEGAL_DOCS } from './docs';
import { Markdown, parseBlocks } from './Markdown';

let signedIn = false;
vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ me: signedIn ? { id: 'u1' } : null }),
}));

function at(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="legal/:doc" element={<Legal />} />
      </Routes>
    </MemoryRouter>,
  );
}

afterEach(async () => {
  signedIn = false;
  await setLocale('en', { persist: false });
});

const H2 = {
  privacy: ['1. Who we are', '3. What we collect', '5. How long we keep things', '9. Your rights and choices', '10. Cookies and data on your device'],
  terms: ['2. What Clearspeak is', '5. The free plan and its limits', '6. Paid plans', '7. Your content and your recordings', '12. Limits of our responsibility'],
} as const;

describe('legal pages (FIX-003 draft text)', () => {
  it.each([
    ['privacy', 'Privacy policy'],
    ['terms', 'Terms of service'],
  ] as const)('renders the %s draft with its banner and headings', (doc, title) => {
    at(`/legal/${doc}`);
    expect(screen.getByRole('heading', { level: 1, name: title })).toBeInTheDocument();
    expect(screen.getByRole('note')).toHaveTextContent('Draft for legal review, not yet in force.');
    for (const h of H2[doc]) expect(screen.getByRole('heading', { level: 2, name: h })).toBeInTheDocument();
    expect(screen.getAllByText(/\[TO FILL/).length).toBeGreaterThan(3);
  });

  it('shows the text as English with a translated notice in other languages', async () => {
    await setLocale('ja', { persist: false });
    at('/legal/terms');
    expect(screen.getByText('現在は英語版のみです。')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: '6. Paid plans' }).closest('[lang="en"]')).not.toBeNull();
    expect(screen.getByRole('note')).toHaveTextContent('Draft for legal review, not yet in force.');
  });

  it('has no language notice in English', () => {
    at('/legal/privacy');
    expect(screen.queryByText('Available in English only for now.')).toBeNull();
  });

  it('links signed-in readers to Your data', () => {
    signedIn = true;
    at('/legal/privacy');
    expect(screen.getByRole('link', { name: 'Account, Your data' })).toHaveAttribute('href', '/account/privacy');
  });

  it('keeps an unknown /legal/x as not found', () => {
    at('/legal/x');
    expect(screen.getByRole('heading', { level: 1, name: 'Page not found' })).toBeInTheDocument();
    expect(screen.queryByRole('note')).toBeNull();
  });

  it('every draft starts with the banner line', () => {
    for (const src of Object.values(LEGAL_DOCS)) {
      expect(src).toContain('> Draft for legal review, not yet in force.');
    }
  });
});

describe('Markdown subset', () => {
  it('parses headings, lists and paragraphs', () => {
    const b = parseBlocks('# T\n\n> note\n\nHello\nworld\n\n- a\n- b\n  more\n\n## H');
    expect(b).toEqual([
      { kind: 'h', level: 1, text: 'T' },
      { kind: 'note', text: 'note' },
      { kind: 'p', text: 'Hello world' },
      { kind: 'ul', items: ['a', 'b more'] },
      { kind: 'h', level: 2, text: 'H' },
    ]);
  });

  it('never injects HTML and drops unsafe links', () => {
    const { container } = render(
      <MemoryRouter>
        <Markdown source={'# T\n\n<img src=x onerror=alert(1)> **bold** [bad](javascript:alert(1)) [ok](https://example.com) [in](/legal/terms)'} />
      </MemoryRouter>,
    );
    expect(container.querySelector('img')).toBeNull();
    expect(container.textContent).toContain('<img src=x onerror=alert(1)>');
    const links = within(container).getAllByRole('link');
    expect(links.map((l) => l.getAttribute('href'))).toEqual(['https://example.com', '/legal/terms']);
    expect(container.textContent).toContain('bad');
    expect(container.querySelector('strong')?.textContent).toBe('bold');
  });
});
