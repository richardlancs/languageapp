import { expect, test } from './fixtures';
import { noHScroll, recordTake, setScenario, signUpAndOnboard } from './helpers';

/** Runs against Prism (REST) and the WebSocket stub in mock/vite-mock-plugin.ts. */

test('register -> onboarding -> drill -> results (WebSocket result)', async ({ page }) => {
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);

  const upload = page.waitForRequest((r) => r.url().endsWith('/v1/attempts') && r.method() === 'POST');
  await recordTake(page);
  const req = await upload;
  expect(req.headers()['content-type']).toMatch(/^multipart\/form-data/);
  expect(req.headers()['idempotency-key']).toBeTruthy();

  await expect(page).toHaveURL(/\/result\//, { timeout: 15_000 });
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/sounds were clear|Let’s work on/);
  await expect(page.getByRole('img', { name: 'Overall score 62 out of 100' })).toBeVisible();
  await expect(page.getByRole('status').filter({ hasText: 'Results ready' })).toBeAttached();

  await noHScroll(page);
  const chips = page.getByRole('group', { name: 'Sounds in think' }).getByRole('button');
  await expect(chips).toHaveCount(4);
  await expect(chips.nth(0)).toHaveAttribute('data-verdict', 'miss');
  await expect(chips.nth(0)).toContainText('said /s/');
  await expect(chips.nth(3)).toHaveAttribute('data-verdict', 'missing');
  await chips.nth(1).click();
  await expect(chips.nth(1)).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByText(/tongue/)).toBeVisible();

  // keyboard: tab to a chip and activate it
  await chips.nth(0).focus();
  await page.keyboard.press('Enter');
  await expect(chips.nth(0)).toHaveAttribute('aria-pressed', 'true');

  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByRole('button', { name: 'Record' })).toBeVisible();
});

test('scoring failure over the WebSocket shows retry copy', async ({ page }) => {
  await setScenario(page, 'scoring_timeout');
  await signUpAndOnboard(page);
  await recordTake(page);
  const alert = page.getByRole('alert');
  await expect(alert).toContainText('Scoring took too long', { timeout: 15_000 });
  await expect(alert).toContainText("That's on our side");
  await expect(alert.getByRole('button', { name: 'Send again' })).toBeVisible();
  await setScenario(page, 'scored');
});

test('silent WebSocket falls back to polling GET /v1/attempts/{id}', async ({ page }) => {
  await setScenario(page, 'ws_silent');
  await signUpAndOnboard(page);
  const poll = page.waitForRequest((r) => /\/v1\/attempts\/[0-9a-f-]+$/.test(r.url()), { timeout: 15_000 });
  await recordTake(page);
  await poll;
  await expect(page).toHaveURL(/\/result\//, { timeout: 15_000 });
  await setScenario(page, 'scored');
});

test('sign up without a goal, log out and log back in', async ({ page }) => {
  await signUpAndOnboard(page, { goal: false });
  await page.getByRole('link', { name: 'Account' }).click();
  const logout = page.waitForRequest((r) => r.url().endsWith('/v1/auth/logout'));
  await page.getByRole('button', { name: 'Log out' }).click();
  expect((await logout).headers()['x-csrf-token']).toBeTruthy();
  await expect(page).toHaveURL(/\/welcome$/);
  await page.goto('/practice');
  await expect(page).toHaveURL(/\/welcome$/);
  await page.getByRole('banner').getByRole('link', { name: 'Log in' }).click();
  await page.getByLabel('Email').fill('ann@example.com');
  await page.getByLabel('Password').fill('correct-horse-battery-staple');
  await page.getByRole('button', { name: 'Log in' }).click();
  await expect(page).toHaveURL(/\/today$/);
  await expect(page.getByRole('button', { name: 'Google' })).toHaveCount(0);
});
