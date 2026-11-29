import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { TAKE_JSON, type Take } from './fixture';

/**
 * Real stack: Vite (no mock) -> api-gateway :8080 -> scoring (ONNX) -> Postgres + SeaweedFS.
 * Chrome's fake microphone plays a padded TTS reference clip (see fixture.ts).
 */
test('register -> onboarding -> drill -> record -> real result', async ({ page }) => {
  const take = JSON.parse(readFileSync(TAKE_JSON, 'utf8')) as Take;
  const email = `e2e-${Date.now()}-${Math.random().toString(36).slice(2, 8)}@example.com`;

  await page.goto('/');
  await page.getByRole('link', { name: 'Get started' }).click();
  await expect(page.getByRole('link', { name: 'Continue with Google' })).toHaveCount(0); // /v1/config: google=false
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill('correct-horse-battery-staple');
  await page.getByRole('button', { name: 'Continue' }).click();

  await page.locator('label.opt', { hasText: '普通话' }).click();
  await page.getByRole('button', { name: 'Continue' }).click();
  await page.locator('label.opt', { hasText: 'Job interviews' }).click();
  await page.getByRole('button', { name: 'Continue' }).click();
  await page.getByLabel('I am 18 or older.').check();
  const reg = page.waitForResponse((r) => r.url().endsWith('/v1/auth/register'));
  await page.getByRole('button', { name: 'Agree and continue' }).click();
  expect((await reg).status()).toBe(201);

  await page.getByRole('button', { name: 'Start mic check' }).click();
  await expect(page.getByRole('meter', { name: 'Level' })).toBeVisible();
  await page.getByRole('button', { name: /Start practicing|Skip for now/ }).first().click();
  // Phase 2: onboarding lands on Today; the item list is under Practice.
  await expect(page).toHaveURL(/\/today$/);
  await page.goto('/practice');

  // Real item list from the seeded bank
  await expect(page.getByRole('list', { name: 'Practice items' }).getByRole('link').first()).toBeVisible();
  await page.goto(`/practice/${take.itemId}`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(take.text);

  await page.getByRole('button', { name: 'Record' }).click();
  await expect(page.getByRole('button', { name: 'Stop recording' })).toBeVisible();
  // The clip has 4 s of trailing silence: silence auto-stop should end the take; stop by hand as a fallback.
  const stop = page.getByRole('button', { name: 'Stop recording' });
  await stop.waitFor({ state: 'detached', timeout: take.durationMs + 3500 }).catch(async () => {
    if (await stop.isVisible()) await stop.click();
  });

  await expect(page).toHaveURL(/\/result\//, { timeout: 20_000 });
  await expect(page.getByRole('img', { name: /Overall score \d+ out of 100/ })).toBeVisible();
  const words = page.getByRole('group', { name: 'Words. Choose one to see its sounds.' }).getByRole('button');
  expect(await words.count()).toBeGreaterThanOrEqual(5);

  const latency = await page.evaluate(() => {
    const m = performance.measure('cs:stop->results', 'cs:stop', 'cs:results-shown');
    return Math.round(m.duration);
  });
  const score = await page.getByRole('img', { name: /Overall score/ }).getAttribute('aria-label');
  const verdicts = await page.locator('[data-verdict]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.verdict));
  console.log(`[real] item=${take.contentId} "${take.text}" ${score}; stop->results ${latency} ms; verdicts=${verdicts.join(',')}`);
  test.info().annotations.push({ type: 'latency_ms', description: String(latency) });
  expect(latency).toBeLessThan(5000);
});
