import { expect, type Page } from '@playwright/test';

/** Shared steps for the mock e2e tests (Prism + mock/vite-mock-plugin.ts). */

export async function setScenario(page: Page, scenario: 'scored' | 'scoring_timeout' | 'ws_silent') {
  const res = await page.request.post('/__mock/scenario', { data: { scenario } });
  expect(res.status()).toBe(204);
}

/** No horizontal page scroll (checked at 360 px in the chrome-mobile project). */
export async function noHScroll(page: Page) {
  const [sw, cw] = await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.clientWidth]);
  expect(sw, `page scrolls sideways at ${page.url()}`).toBeLessThanOrEqual(cw);
}

/** Radio cards: the learner taps the card (label); the native radio must end up checked. */
export async function pick(page: Page, text: string) {
  await page.locator('label.opt', { hasText: text }).click();
  await expect(page.getByRole('radio', { name: new RegExp(text.replace(/[()]/g, '\\$&')) })).toBeChecked();
}

export async function signUpAndOnboard(page: Page, { goal = true }: { goal?: boolean } = {}) {
  await page.goto('/');
  await expect(page).toHaveURL(/\/welcome$/);
  await page.getByRole('main').getByRole('link', { name: 'Start free' }).first().click();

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
  // Required consents are labelled checks (not switches): they cannot be turned off.
  await expect(page.getByRole('listitem').filter({ hasText: 'Process my recordings to score them' })).toContainText('Required');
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
  // The fake device plays a beep, which is not speech, so the check does not pass and only Skip shows.
  // ("Start practicing" appears only once a voice is heard.)
  const start = page.getByRole('button', { name: 'Start practicing' });
  const skip = page.getByRole('button', { name: 'Skip for now' });
  await skip.or(start).first().waitFor();
  if (await start.isVisible()) await start.click();
  else await skip.click();
  // Phase 2: home is Today (placement on first run).
  await expect(page).toHaveURL(/\/today$/);
  await noHScroll(page);
}

/** Record one take on the current prompt with the keyboard (Space on the record button). */
export async function speak(page: Page) {
  const record = page.getByRole('button', { name: 'Record' });
  await record.focus();
  await page.keyboard.press('Space');
  const stop = page.getByRole('button', { name: 'Stop recording' });
  await expect(stop).toHaveAttribute('aria-pressed', 'true');
  await page.waitForTimeout(1200);
  // auto-stop on silence may already have fired
  if (await stop.isVisible()) await stop.click();
}

/** Learn is one destination in the main nav; Courses and Practice are tabs inside it. */
export async function openLearn(page: Page, tab: 'Courses' | 'Practice') {
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Learn' }).click();
  await page.getByRole('navigation', { name: 'Learn' }).getByRole('link', { name: tab, exact: true }).click();
}

export async function recordTake(page: Page) {
  await openLearn(page, 'Practice');
  await page.getByRole('link', { name: /think \/ sink/ }).first().click();
  await expect(page.getByRole('heading', { name: 'think / sink' })).toBeVisible();
  // The IPA spelling sits behind "Show sounds".
  await page.getByRole('button', { name: 'Show sounds' }).click();
  await expect(page.getByText('θ ɪ ŋ k / s ɪ ŋ k')).toBeVisible();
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
