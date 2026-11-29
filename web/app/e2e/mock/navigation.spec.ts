import { expect, test } from './fixtures';
import { recordTake, setScenario, signUpAndOnboard } from './helpers';

/** P5-UX-9: one primary action per screen, and the next step is in reach without scrolling. */

async function primaries(page: import('@playwright/test').Page): Promise<string[]> {
  return page.locator('.btn.primary:visible').evaluateAll((els) => els.map((e) => (e.textContent ?? '').trim()));
}

test('every main screen has at most one primary action', async ({ page }) => {
  test.setTimeout(180_000);
  for (const path of ['/welcome', '/signup', '/login', '/pricing']) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    const p = await primaries(page);
    expect(p.length, `${path}: ${p.join(', ')}`).toBeLessThanOrEqual(1);
  }
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  for (const path of ['/today', '/practice', '/speak', '/progress', '/reports', '/account', '/account/billing', '/account/privacy']) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await page.waitForLoadState('networkidle');
    const p = await primaries(page);
    expect(p.length, `${path}: ${p.join(', ')}`).toBeLessThanOrEqual(1);
  }
  await recordTake(page);
  await expect(page).toHaveURL(/\/result\//, { timeout: 15_000 });
  await expect(page.getByRole('img', { name: /Overall score/ })).toBeVisible();
  const p = await primaries(page);
  expect(p, 'results').toEqual(['Next']);
});

test('Today: the next step is visible without scrolling on a small phone', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 667 });
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  await page.goto('/today');
  const primary = page.locator('.btn.primary:visible').first();
  await expect(primary).toBeVisible();
  const box = (await primary.boundingBox())!;
  expect(box.y + box.height, 'primary action is above the fold').toBeLessThanOrEqual(667);
});
