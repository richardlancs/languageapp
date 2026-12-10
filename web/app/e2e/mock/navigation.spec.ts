import { expect, test } from './fixtures';
import { recordTake, setScenario, signUpAndOnboard } from './helpers';

/** P5-UX-9: one primary action per screen, and the next step is in reach without scrolling. */

/**
 * The landing page is a long scrolling page: the hero button and the closing button are the same
 * action in two places, never visible together. So on /welcome the rule is "one primary in view".
 */
// Button labels without their keyboard hint (<kbd>, aria-hidden).
async function primariesInView(page: import('@playwright/test').Page): Promise<string[]> {
  return page.locator('.btn.primary:visible').evaluateAll((els) =>
    els
      .filter((e) => {
        const r = e.getBoundingClientRect();
        return r.bottom > 0 && r.top < window.innerHeight;
      })
      .map((e) => Array.from(e.childNodes as unknown as ArrayLike<ChildNode>).filter((n) => n.nodeName !== 'KBD').map((n) => n.textContent ?? '').join('').trim()),
  );
}

async function primaries(page: import('@playwright/test').Page): Promise<string[]> {
  return page.locator('.btn.primary:visible').evaluateAll((els) => els.map((e) => Array.from(e.childNodes as unknown as ArrayLike<ChildNode>).filter((n) => n.nodeName !== 'KBD').map((n) => n.textContent ?? '').join('').trim()));
}

test('every main screen has at most one primary action', async ({ page }) => {
  test.setTimeout(180_000);
  for (const path of ['/welcome', '/signup', '/login', '/pricing']) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    const p = path === '/welcome' ? await primariesInView(page) : await primaries(page);
    expect(p.length, `${path}: ${p.join(', ')}`).toBeLessThanOrEqual(1);
    if (path === '/welcome') {
      // Scrolled to the end, the closing button is the one primary in view.
      await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
      const end = await primariesInView(page);
      expect(end.length, `${path} (end): ${end.join(', ')}`).toBe(1);
    }
  }
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  for (const path of ['/today', '/courses', '/courses/r-and-l', '/practice', '/speak', '/progress', '/reports', '/account', '/account/billing', '/account/privacy']) {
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
  expect(p, 'results').toEqual(['Next sentence']);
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

test('command palette: Enter on Today opens the chosen course, not Today’s own start', async ({ page }) => {
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  await expect(page).toHaveURL(/\/today$/);
  await expect(page.locator('html')).toHaveAttribute('data-shell', 'app');
  await page.keyboard.press('Control+k');
  const box = page.locator('dialog[open] [role="combobox"]');
  await expect(box).toBeFocused();
  await box.fill('TH sounds');
  // Courses arrive with the palette's first open; Enter picks the top option once it is there.
  await expect(page.getByRole('option', { name: /TH sounds/ }).first()).toBeVisible();
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/\/courses\/th-sounds$/);
});

test('shortcuts: G then P goes to Progress, ? opens the shortcut sheet', async ({ page }) => {
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  await expect(page).toHaveURL(/\/today$/);
  await expect(page.locator('html')).toHaveAttribute('data-shell', 'app');
  await page.locator('#main').focus();
  await page.keyboard.press('g');
  await page.keyboard.press('p');
  await expect(page).toHaveURL(/\/progress$/);
  await page.keyboard.press('Shift+?');
  await expect(page.getByRole('dialog', { name: 'Keyboard shortcuts' })).toBeVisible();
});
