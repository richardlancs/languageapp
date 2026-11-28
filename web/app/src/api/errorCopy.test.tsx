import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';
import { ErrorNotice } from '../components/ui';
import { ERROR_COPY, errorCopy, micFixSteps } from './errorCopy';

/** ErrorCode enum straight from the contract, so new codes cannot slip through. */
function contractErrorCodes(): string[] {
  const yaml = readFileSync(resolve(process.cwd(), '../../openapi/openapi.yaml'), 'utf8');
  const block = yaml.split('    ErrorCode:\n')[1].split('\n    Phoneme:')[0];
  return [...block.matchAll(/^\s+- ([a-z_]+)$/gm)].map((m) => m[1]);
}

const AUDIO = ['audio_silent', 'audio_clipped', 'audio_too_short', 'audio_too_long', 'audio_undecodable', 'unsupported_media_type', 'payload_too_large'];

describe('error copy', () => {
  it('has friendly copy for every ErrorCode in openapi.yaml', () => {
    const codes = contractErrorCodes();
    expect(codes.length).toBeGreaterThanOrEqual(22);
    for (const c of codes) {
      expect(ERROR_COPY, c).toHaveProperty(c);
      expect(ERROR_COPY[c as keyof typeof ERROR_COPY].title.length).toBeGreaterThan(5);
    }
  });

  it('audio problems ask for a new recording; server hiccups offer a retry', () => {
    for (const c of AUDIO) expect(errorCopy(c).action, c).toBe('record_again');
    for (const c of ['scoring_timeout', 'scoring_unavailable', 'internal', 'network', 'rate_limited']) expect(errorCopy(c).action, c).toBe('retry');
  });

  it('never blames the learner for our failures', () => {
    expect(errorCopy('scoring_timeout').body).toMatch(/our side/);
  });

  it('unknown codes fall back to the generic message', () => {
    expect(errorCopy('something_new')).toBe(ERROR_COPY.internal);
  });

  it.each(AUDIO.concat(['scoring_timeout']))('ErrorNotice for %s shows a retry button', (code) => {
    const onRetry = vi.fn();
    render(
      <MemoryRouter>
        <ErrorNotice code={code} onRetry={onRetry} />
      </MemoryRouter>,
    );
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent(ERROR_COPY[code as keyof typeof ERROR_COPY].title);
    screen.getByRole('button', { name: code === 'scoring_timeout' ? 'Try again' : 'Record again' }).click();
    expect(onRetry).toHaveBeenCalled();
  });

  it('consent_required links to Account; mic_denied shows browser fix steps', () => {
    render(
      <MemoryRouter>
        <ErrorNotice code="consent_required" />
        <ErrorNotice code="mic_denied" onRetry={() => undefined} />
      </MemoryRouter>,
    );
    expect(screen.getByRole('link', { name: 'Open Account' })).toHaveAttribute('href', '/account');
    expect(screen.getAllByRole('listitem').length).toBeGreaterThan(1);
  });

  it('mic fix steps differ per browser', () => {
    expect(micFixSteps('Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Safari')[0]).toMatch(/Settings app/);
    expect(micFixSteps('Firefox/140')[1]).toMatch(/Blocked/);
    expect(micFixSteps('Chrome/140')[0]).toMatch(/lock icon/);
  });
});
