import { expect, test, type Page } from '@playwright/test';

/** Runs against Prism (REST) and the WebSocket stub in mock/vite-mock-plugin.ts. */

async function setScenario(page: Page, scenario: 'scored' | 'scoring_timeout' | 'ws_silent') {
  const res = await page.request.post('/__mock/scenario', { data: { scenario } });
  expect(res.status()).toBe(204);
}

/** No horizontal page scroll (checked at 360 px in the chrome-mobile project). */
async function noHScroll(page: Page) {
  const [sw, cw] = await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.clientWidth]);
  expect(sw, `page scrolls sideways at ${page.url()}`).toBeLessThanOrEqual(cw);
}

/** Radio cards: the learner taps the card (label); the native radio must end up checked. */
async function pick(page: Page, text: string) {
  await page.locator('label.opt', { hasText: text }).click();
  await expect(page.getByRole('radio', { name: new RegExp(text.replace(/[()]/g, '\\$&')) })).toBeChecked();
}

async function signUpAndOnboard(page: Page, { goal = true }: { goal?: boolean } = {}) {
  await page.goto('/');
  await expect(page).toHaveURL(/\/welcome$/);
  await page.getByRole('link', { name: 'Get started' }).click();

  // Account details (client-side validation first)
  await page.getByLabel('Email').fill('ann@example.com');
  await page.getByLabel('Password').fill('short');
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page.getByText('Use at least 12 characters')).toBeVisible();
  await page.getByLabel('Password').fill('correct-horse-battery-staple');
  await page.getByRole('button', { name: 'Continue' }).click();

  // 1. Language
  await expect(page.getByRole('heading', { name: "What's your first language?" })).toBeVisible();
  await pick(page, '日本語');
  await page.getByRole('button', { name: 'Continue' }).click();

  // 2. Goal and accent
  if (goal) await pick(page, 'Speaking at work');
  await pick(page, 'British (UK)');
  await page.getByRole('button', { name: 'Continue' }).click();

  // 3. Consent + age
  await expect(page.getByRole('heading', { name: 'Your voice, your choice' })).toBeVisible();
  const training = page.getByRole('switch', { name: 'Help improve the scoring' });
  await expect(training).toHaveAttribute('aria-checked', 'false');
  await expect(page.getByRole('switch', { name: 'Process my recordings to score them' })).toHaveAttribute('aria-checked', 'true');
  await page.getByRole('button', { name: 'Agree and continue' }).click();
  await expect(page.getByText('Please confirm you are 18 or older')).toBeVisible();
  await noHScroll(page);
  await page.getByLabel('I am 18 or older.').check();

  const registerReq = page.waitForRequest((r) => r.url().endsWith('/v1/auth/register'));
  const patchReq = goal ? page.waitForRequest((r) => r.url().endsWith('/v1/me') && r.method() === 'PATCH') : null;
  await page.getByRole('button', { name: 'Agree and continue' }).click();
  const body = (await registerReq).postDataJSON();
  expect(body).toMatchObject({ email: 'ann@example.com', l1: 'ja', target_accent: 'uk', age_confirmed: true });
  expect(body.consents).toHaveLength(6);
  expect(body.consents.find((c: { type: string }) => c.type === 'model_training').granted).toBe(false);
  // double-submit CSRF header on the first cookie-authenticated unsafe request
  if (patchReq) expect((await patchReq).headers()['x-csrf-token']).toMatch(/^[0-9a-f]{32}$/);

  // 4. Mic check (fake device)
  await expect(page.getByRole('heading', { name: "Let's check your microphone" })).toBeVisible();
  await page.getByRole('button', { name: 'Start mic check' }).click();
  await expect(page.getByRole('meter', { name: 'Level' })).toBeVisible();
  const start = page.getByRole('button', { name: 'Start practising' });
  // The fake device's beep may or may not count as speech; skipping is allowed either way.
  await start.waitFor();
  if (await start.isEnabled({ timeout: 4000 }).catch(() => false)) await start.click();
  else await page.getByRole('button', { name: 'Skip for now' }).click();
  await expect(page).toHaveURL(/\/practice$/);
  await noHScroll(page);
}

async function recordTake(page: Page) {
  await page.getByRole('link', { name: /think \/ sink/ }).first().click();
  await expect(page.getByRole('heading', { name: 'think / sink' })).toBeVisible();
  await expect(page.getByText('TH IH NG K / S IH NG K')).toBeVisible();
  const record = page.getByRole('button', { name: 'Record' });
  await record.focus();
  await page.keyboard.press('Space');
  const stop = page.getByRole('button', { name: 'Stop recording' });
  await expect(stop).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByText(/Recording 0:0\d \/ 0:30/)).toBeVisible();
  await noHScroll(page);
  await page.waitForTimeout(1500);
  // auto-stop on silence may already have fired
  if (await stop.isVisible()) await stop.click();
}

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
  await expect(chips.nth(0)).toContainText('said S');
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
  await page.getByRole('link', { name: 'I have an account' }).click();
  await page.getByLabel('Email').fill('ann@example.com');
  await page.getByLabel('Password').fill('correct-horse-battery-staple');
  await page.getByRole('button', { name: 'Log in' }).click();
  await expect(page).toHaveURL(/\/practice$/);
  await expect(page.getByRole('button', { name: 'Google' })).toHaveCount(0);
});
