import { expect, test } from './fixtures';
import { setScenario, signUpAndOnboard } from './helpers';

/** P5-UX-3 and P5-UX-4: reduced motion, press feedback and the preloaded next drill. */

test('reduced motion: nothing animates on the main screens', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  for (const path of ['/today', '/courses', '/courses/r-and-l', '/practice', '/progress', '/speak', '/account']) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await page.waitForTimeout(400);
    const running = await page.evaluate(() =>
      document
        .getAnimations()
        .filter((a) => a.playState === 'running')
        .map((a) => (a as CSSAnimation).animationName ?? (a as CSSTransition).transitionProperty ?? 'unknown'),
    );
    expect(running, `animations still running on ${path}`).toEqual([]);
  }
});

test('press feedback: lesson cards and buttons respond within 100 ms of pointer-down', async ({ page }) => {
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  await page.goto('/practice');
  const card = page.getByRole('link', { name: /think \/ sink/ }).first();
  await expect(card).toBeVisible();
  const box = (await card.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  // Start watching, then press; the scale must change before the button is released.
  const watch = card.evaluate(
    (el) =>
      new Promise<number>((resolve) => {
        const t0 = performance.now();
        const tick = () => {
          if (getComputedStyle(el).transform !== 'none') resolve(performance.now() - t0);
          else if (performance.now() - t0 > 1000) resolve(Infinity);
          else requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      }),
  );
  await page.mouse.down();
  const ms = await watch;
  await page.mouse.up({ button: 'left' });
  expect(ms).toBeLessThan(100);
});

test('a lesson starts loading on touch: the drill shows within 300 ms of the tap', async ({ page }) => {
  // The Prism mock serves example ids, so "Next" on results has no next item to preload here;
  // the same cache serves a card that was hovered or pressed.
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  await page.goto('/practice');
  const card = page.getByRole('link', { name: /think \/ sink/ }).first();
  await card.hover();
  await page.waitForLoadState('networkidle');
  const t0 = Date.now();
  await card.click();
  await expect(page.getByRole('button', { name: 'Record' })).toBeVisible();
  expect(Date.now() - t0).toBeLessThan(300);
});
