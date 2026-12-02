import { expect, test } from './fixtures';
import { noHScroll, recordTake, setScenario, signUpAndOnboard } from './helpers';

/**
 * Phase 5A: the results screen tells the truth about a strong accent. The WebSocket stub only replays
 * the OpenAPI example (no levels), so this spec rewrites the `attempt.result` frame in the browser.
 */
type Frame = { type?: string; payload?: { result?: { words: { phones: Record<string, unknown>[] }[]; utterance_check: unknown; strictness: unknown } } };

async function patchResult(page: import('@playwright/test').Page, edit: (r: NonNullable<NonNullable<Frame['payload']>['result']>) => void) {
  await page.routeWebSocket(/\/v1\/ws/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      try {
        const f = JSON.parse(String(m)) as Frame;
        if (f.type === 'attempt.result' && f.payload?.result) {
          edit(f.payload.result);
          ws.send(JSON.stringify(f));
          return;
        }
      } catch {
        // not JSON: pass through
      }
      ws.send(m);
    });
  });
}

test('strong accent: shows close and different sounds, never "all clear"', async ({ page }) => {
  await setScenario(page, 'scored');
  await patchResult(page, (r) => {
    const levels = [['wrong', 'native', 'accented', 'wrong'], ['native', 'accented', 'unjudged', 'native']] as const;
    r.words.forEach((w, i) =>
      w.phones.forEach((p, j) => {
        p.level = levels[i][j];
        p.p_accented = null;
        p.p_wrong = null;
        p.confidence = 0.3;
      }),
    );
    r.words[0].phones[0].error = 'substitution';
    r.words[0].phones[3].error = 'deletion';
    r.words[0].phones[3].recognized = null;
    r.utterance_check = { status: 'matched', target_coverage_0_1: 0.95, recognised_phones: null, recognised_text: null };
    r.strictness = 'clear';
  });
  await signUpAndOnboard(page);
  await recordTake(page);
  await expect(page).toHaveURL(/\/result\//, { timeout: 15_000 });
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/Let’s work on/);
  const chips = page.getByRole('group', { name: 'Sounds in think' }).getByRole('button');
  await expect(chips.nth(0)).toHaveAttribute('data-verdict', 'miss');
  await expect(chips.nth(2)).toHaveAttribute('data-verdict', 'close');
  await chips.nth(2).click();
  await expect(page.getByText(/understandable, but not quite the English sound/)).toBeVisible();
  await noHScroll(page);
});

test('off-target take: retry message instead of a score', async ({ page }) => {
  await setScenario(page, 'scored');
  await patchResult(page, (r) => {
    r.utterance_check = { status: 'off_target', target_coverage_0_1: 0.1, recognised_phones: null, recognised_text: 'sing a song' };
  });
  await signUpAndOnboard(page);
  await recordTake(page);
  await expect(page).toHaveURL(/\/result\//, { timeout: 15_000 });
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/didn’t sound like the sentence/);
  await expect(page.getByRole('img', { name: /Overall score/ })).toHaveCount(0);
  // The way forward: the target sentence, a way to hear it, what we heard, Record again (primary) and Next sentence.
  await expect(page.getByTestId('retry-target')).toBeVisible();
  await expect(page.getByTestId('retry-target')).not.toBeEmpty();
  await expect(page.getByRole('button', { name: 'Listen to the example' })).toBeVisible();
  await expect(page.getByText('We heard: “sing a song”')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Record again' })).toHaveClass(/primary/);
  await expect(page.getByRole('button', { name: 'Next sentence' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Try again' })).toHaveCount(0);
});
