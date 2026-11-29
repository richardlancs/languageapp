import { expect, test } from './fixtures';
import { recordTake, setScenario, signUpAndOnboard } from './helpers';

/**
 * Design QA screenshots (P5-UX-11): one PNG per key screen, for before/after review in UX PRs.
 * Skipped unless SCREENS_DIR is set, so the normal e2e run is unchanged:
 *   SCREENS_DIR=/tmp/shots pnpm exec playwright test e2e/mock/screens.spec.ts --project=chrome --project=chrome-mobile
 * Animations are frozen so shots compare cleanly.
 */
const dir = process.env.SCREENS_DIR;

test.skip(!dir, 'set SCREENS_DIR to capture screenshots');

test('capture key screens', async ({ page }, info) => {
  test.setTimeout(120_000);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const shot = async (name: string) => {
    await page.waitForLoadState('networkidle').catch(() => undefined);
    await page.screenshot({ path: `${dir}/${info.project.name}/${name}.png`, fullPage: true, animations: 'disabled' });
  };

  await page.goto('/welcome');
  await shot('01-welcome');
  await page.goto('/signup');
  await shot('02-signup');

  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  await shot('03-today');

  await page.goto('/practice');
  await expect(page.getByRole('link', { name: /think \/ sink/ }).first()).toBeVisible();
  await shot('04-practice-list');

  await recordTake(page);
  await expect(page).toHaveURL(/\/result\//, { timeout: 15_000 });
  await expect(page.getByRole('img', { name: /Overall score/ })).toBeVisible();
  await shot('05-results');

  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByRole('button', { name: 'Record' })).toBeVisible();
  await shot('06-drill');

  for (const [name, path] of [
    ['07-progress', '/progress'],
    ['08-speak', '/speak'],
    ['09-pricing', '/pricing'],
    ['10-account', '/account'],
  ] as const) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await shot(name);
  }
});
