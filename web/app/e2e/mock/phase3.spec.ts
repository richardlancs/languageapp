import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { noHScroll, setScenario, signUpAndOnboard } from './helpers';

/** Phase 3 against Prism + mock/phase3-mock.ts (streamed audio over the WebSocket stub). */

const catalog = (tag: string) => JSON.parse(readFileSync(resolve(process.cwd(), `src/i18n/locales/${tag}.json`), 'utf8')) as Record<string, string>;

async function goSpeak(page: Page) {
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Speak' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Speak' })).toBeVisible();
}

/** Records with the fake microphone for `ms`, then stops with the keyboard. */
async function speakFor(page: Page, ms: number) {
  const record = page.getByRole('button', { name: 'Record' });
  await record.focus();
  await page.keyboard.press('Space');
  const stop = page.getByRole('button', { name: 'Stop recording' });
  await expect(stop).toHaveAttribute('aria-pressed', 'true');
  await page.waitForTimeout(ms);
  await stop.click();
}

test.beforeEach(async ({ page }) => {
  await setScenario(page, 'scored');
});

test('free speech: streamed answer with live partials, then intelligibility and "not sure" words', async ({ page }) => {
  await signUpAndOnboard(page);
  await goSpeak(page);
  // listen before the screen opens its socket
  const frames: number[] = [];
  page.on('websocket', (ws) => ws.on('framesent', (f) => typeof f.payload !== 'string' && frames.push(f.payload.length)));
  await page.getByRole('link', { name: /Describe what is happening/ }).click();
  await expect(page.getByRole('img', { name: /cafe table/ })).toBeVisible();

  const record = page.getByRole('button', { name: 'Record' });
  await record.click();
  await expect(page.getByText(/Recording 0:0\d \/ 1:00/)).toBeVisible();
  // live partial transcript grows while speaking
  await expect(page.getByTestId('live-transcript')).toContainText('picture', { timeout: 10_000 });
  await noHScroll(page);
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: 'Stop recording' }).click();

  await expect(page.getByRole('heading', { name: 'Your answer' })).toBeVisible({ timeout: 15_000 });
  expect(frames.length).toBeGreaterThan(3);
  expect(Math.max(...frames)).toBeLessThanOrEqual(65_536 + 4);

  await expect(page.getByRole('img', { name: /Easy to understand: 71 out of 100/ })).toBeVisible();
  const transcript = page.getByLabel('Transcript of your answer');
  await expect(transcript.locator('[data-verdict="unsure"]').first()).toBeVisible();
  await expect(transcript).toContainText('(not sure)');
  // low-confidence words are never shown as errors
  await expect(page.getByRole('alert')).toHaveCount(0);
  await expect(page.getByText(/so they have no score. That is not a mistake/)).toBeVisible();
  await noHScroll(page);
  await page.getByRole('button', { name: 'Answer again' }).click();
  await expect(page.getByRole('button', { name: 'Record' })).toBeVisible();
});

test('conversation: three turns with partner audio, recasts and a summary', async ({ page }) => {
  await signUpAndOnboard(page);
  await goSpeak(page);
  const audio: string[] = [];
  page.on('request', (r) => /\/turns\/\d+\/audio$/.test(r.url()) && audio.push(r.url()));
  await page.getByRole('button', { name: 'Start conversation: Job interview for a software role' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Job interview for a software role' })).toBeVisible();
  const turns = page.getByTestId('turns').getByRole('listitem');
  await expect(turns).toHaveCount(1);
  await expect(turns.first()).toContainText('Thanks for coming in');

  for (let n = 1; n <= 3; n++) {
    await expect(page.getByTestId('conv-status')).toContainText('Your turn', { timeout: 10_000 });
    await speakFor(page, 1200);
    // learner turn + partner turn
    await expect(turns).toHaveCount(1 + 2 * n, { timeout: 10_000 });
    const partner = turns.nth(2 * n);
    await expect(partner).toHaveAttribute('data-role', 'partner');
    await expect(partner.locator('[data-recast]')).toHaveCount(1);
    await expect(partner.getByRole('button', { name: `Play turn ${2 * n + 1}` })).toBeVisible({ timeout: 10_000 });
    await expect(turns.nth(2 * n - 1)).not.toContainText('Listening…');
  }
  await expect(page.getByTestId('conv-status')).toContainText('That was your last turn');
  expect(audio.length).toBeGreaterThanOrEqual(3);
  await noHScroll(page);
  await page.getByRole('button', { name: 'End conversation' }).click();
  const summary = page.getByTestId('conversation-summary');
  await expect(summary).toBeVisible();
  await expect(summary).toContainText('Your turns');
  await expect(summary.getByText('3', { exact: true }).first()).toBeVisible();
});

test('pricing -> checkout redirect -> plan shows Plus', async ({ page }) => {
  await signUpAndOnboard(page);
  await page.goto('/pricing');
  await expect(page.getByRole('heading', { level: 1, name: 'Plans' })).toBeVisible();
  await expect(page.locator('[data-plan="plus"]')).toContainText('/ month');
  await page.locator('label.opt', { hasText: 'Yearly' }).click();
  await expect(page.locator('[data-plan="plus"]')).toContainText('/ year');
  await noHScroll(page);
  const checkout = page.waitForRequest((r) => r.url().endsWith('/v1/billing/checkout'));
  await page.getByRole('button', { name: 'Upgrade to Plus' }).click();
  const body = (await checkout).postDataJSON();
  expect(body).toMatchObject({ plan_id: 'plus', interval: 'year' });
  await expect(page).toHaveURL(/\/pricing\?checkout=success$/);
  await expect(page.getByRole('status').filter({ hasText: 'Your plan updates' })).toBeVisible();
  await page.goto('/account/billing');
  await expect(page.getByTestId('plan-state')).toContainText('Your plan: Plus');
  await expect(page.getByRole('button', { name: 'Manage billing' })).toBeVisible();
});

test('privacy: export link and a scheduled, cancellable deletion', async ({ page }) => {
  await signUpAndOnboard(page);
  await page.goto('/account/privacy');
  const exportForm = page.locator('form', { has: page.getByRole('button', { name: 'Request my data' }) });

  // Export needs the password: none and a wrong one are explained inline, with no "Log in" link.
  await page.getByRole('button', { name: 'Request my data' }).click();
  await expect(exportForm.getByRole('alert')).toContainText('Enter your password to continue');
  await expect(page.getByRole('link', { name: 'Log in' })).toHaveCount(0);
  await exportForm.getByLabel('Password to confirm').fill('not-the-password');
  await page.getByRole('button', { name: 'Request my data' }).click();
  await expect(exportForm.getByRole('alert')).toContainText('That password is not correct');
  await exportForm.getByLabel('Password to confirm').fill('correct-horse-battery-staple');
  await page.getByRole('button', { name: 'Request my data' }).click();
  await expect(page.locator('li[data-kind="export"]')).toContainText('Waiting');
  await page.waitForTimeout(1200);
  await page.reload();
  await expect(page.getByRole('link', { name: 'Download' })).toHaveAttribute('href', /\/v1\/me\/dsar\/.+\/download$/);

  // Delete stays disabled until the box is ticked; then it needs the password too.
  const del = page.getByRole('button', { name: 'Delete my account' });
  await expect(del).toBeDisabled();
  await page.getByLabel('Password', { exact: true }).fill('correct-horse-battery-staple');
  await expect(del).toBeDisabled();
  await page.getByLabel(/I understand that after 7 days/).check();
  await expect(del).toBeEnabled();
  await del.click();
  await expect(page.getByTestId('delete-scheduled')).toContainText('Deletion scheduled');
  await noHScroll(page);
});

test('locale switch renders every locale without overflow', async ({ page }) => {
  await signUpAndOnboard(page);
  for (const tag of ['zh-Hans', 'zh-Hant', 'ja', 'ko', 'vi', 'hi', 'en']) {
    const c = catalog(tag);
    // Phones: in the top bar. Desktop: in the open rail's footer (Account has its own switch too).
    await page.getByTestId('locale-switcher').filter({ visible: true }).first().selectOption(tag);
    await expect(page.locator('html')).toHaveAttribute('lang', tag);
    const nav = page.getByRole('navigation', { name: c['nav.label'] });
    await expect(nav.getByRole('link', { name: c['nav.speak'] })).toBeVisible();
    await nav.getByRole('link', { name: c['nav.speak'] }).click();
    await expect(page.getByRole('heading', { level: 1, name: c['speak.hub.title'] })).toBeVisible();
    await noHScroll(page);
    await page.goto('/pricing');
    await expect(page.getByRole('heading', { level: 1, name: c['billing.pricing.title'] })).toBeVisible();
    await noHScroll(page);
    await page.goto('/account');
    await expect(page.getByRole('heading', { level: 1, name: c['account.title'] })).toBeVisible();
    await noHScroll(page);
  }
  // The choice survives a reload. Prism is stateless (GET /v1/me always answers ui_locale "en", and
  // LocaleSync applies that once /v1/me loads), so keep the saved ui_locale here as the server would.
  // Wait for the save before reloading, and check after /v1/me has loaded, so timing cannot pass it.
  let saved: string | null = null;
  await page.route('**/v1/me', async (route) => {
    const req = route.request();
    if (req.method() === 'PATCH') {
      const body = req.postDataJSON() as { ui_locale?: string };
      if (body.ui_locale) saved = body.ui_locale;
    }
    const res = await route.fetch();
    const me = (await res.json()) as Record<string, unknown>;
    await route.fulfill({ response: res, json: saved ? { ...me, ui_locale: saved } : me });
  });
  const patched = page.waitForResponse((r) => r.url().endsWith('/v1/me') && r.request().method() === 'PATCH');
  await page.getByTestId('locale-switcher').filter({ visible: true }).first().selectOption('ja');
  await patched;
  const meLoaded = page.waitForResponse((r) => r.url().endsWith('/v1/me') && r.request().method() === 'GET');
  await page.reload();
  await meLoaded;
  await expect(page.locator('html')).toHaveAttribute('lang', 'ja');
  await expect(page.getByRole('heading', { level: 1, name: catalog('ja')['account.title'] })).toBeVisible();
  await page.getByTestId('locale-switcher').filter({ visible: true }).first().selectOption('en');
});
