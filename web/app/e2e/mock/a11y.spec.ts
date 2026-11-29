import AxeBuilder from '@axe-core/playwright';
import { expect, test } from './fixtures';
import { recordTake, setScenario, signUpAndOnboard } from './helpers';

/**
 * P5-UX-10: axe (WCAG 2.1 A and AA rules) on every main route, at desktop and 360 px (the
 * chrome and chrome-mobile projects). Serious and critical findings fail the build.
 */
async function audit(page: import('@playwright/test').Page, where: string) {
  const { violations } = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
  const bad = violations
    .filter((v) => v.impact === 'serious' || v.impact === 'critical')
    .map((v) => `${where}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(' ')).slice(0, 3).join(' | ')}`);
  expect(bad, `axe findings on ${where}`).toEqual([]);
}

test('no serious or critical axe findings on the main routes', async ({ page }) => {
  test.setTimeout(180_000);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  for (const path of ['/welcome', '/signup', '/login', '/pricing']) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await audit(page, path);
  }

  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  for (const path of ['/today', '/courses', '/courses/r-and-l', '/courses/for-you', '/practice', '/speak', '/progress', '/reports', '/account', '/account/billing', '/account/privacy']) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await page.waitForLoadState('networkidle');
    await audit(page, path);
  }

  await recordTake(page);
  await expect(page).toHaveURL(/\/result\//, { timeout: 15_000 });
  await expect(page.getByRole('img', { name: /Overall score/ })).toBeVisible();
  await audit(page, 'results');
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByRole('button', { name: 'Record' })).toBeVisible();
  await audit(page, 'drill');
});
