import { expect, test, type Page } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';

/**
 * Keyboard-only walkthrough probes (desktop only). Tabs through each page and records the focus order,
 * whether every stop has a visible focus indicator, whether focus is trapped, and where focus lands after
 * client-side navigation. Output: results/keyboard.json (summarised in report.md by hand).
 */
const APP = 'http://localhost:5190';
type Stop = { tag: string; name: string; visible: boolean };
const out: Record<string, unknown> = {};

async function tabThrough(page: Page, max = 40): Promise<{ stops: Stop[]; noIndicator: string[]; cycled: boolean }> {
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur?.());
  const stops: Stop[] = [];
  const noIndicator: string[] = [];
  let first = '';
  let cycled = false;
  for (let i = 0; i < max; i++) {
    await page.keyboard.press('Tab');
    const s = await page.evaluate(() => {
      const el = document.activeElement as HTMLElement | null;
      if (!el || el === document.body) return null;
      const cs = getComputedStyle(el);
      const outline = cs.outlineStyle !== 'none' && parseFloat(cs.outlineWidth) > 0;
      const shadow = cs.boxShadow !== 'none';
      const name = (el.getAttribute('aria-label') || el.innerText || el.getAttribute('title') || el.getAttribute('name') || '').trim().slice(0, 50);
      return { tag: el.tagName.toLowerCase() + (el.getAttribute('role') ? `[${el.getAttribute('role')}]` : ''), name, visible: outline || shadow, id: el.tagName + name };
    });
    if (!s) { cycled = true; break; }
    if (first && s.id === first) { cycled = true; break; }
    if (!first) first = s.id;
    stops.push({ tag: s.tag, name: s.name, visible: s.visible });
    if (!s.visible) noIndicator.push(`${s.tag} "${s.name}"`);
  }
  return { stops, noIndicator, cycled };
}

test.afterAll(() => {
  mkdirSync('results', { recursive: true });
  writeFileSync('results/keyboard.json', JSON.stringify(out, null, 2));
});

test('keyboard walkthrough', async ({ page }) => {
  await page.goto(`${APP}/welcome`);
  out['skip-link'] = await (async () => {
    await page.keyboard.press('Tab');
    return page.evaluate(() => (document.activeElement as HTMLElement)?.innerText?.slice(0, 40) ?? '');
  })();
  out['/welcome'] = await tabThrough(page);
  await page.goto(`${APP}/signup`);
  out['/signup'] = await tabThrough(page);
  // sign up entirely with the keyboard (Enter submits; radio cards via arrow keys / Space)
  await page.getByLabel('Email').focus();
  await page.keyboard.type('kb@example.com');
  await page.keyboard.press('Tab');
  await page.keyboard.type('correct-horse-battery-staple');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: "What's your first language?" })).toBeVisible();
  out['focus-after-step-nav'] = await page.evaluate(() => `${document.activeElement?.tagName} ${(document.activeElement as HTMLElement)?.innerText?.slice(0, 40)}`);
  out['/onboarding/language'] = await tabThrough(page, 25);
  await page.getByRole('radio', { name: /日本語/ }).focus();
  await page.keyboard.press('Space');
  await page.getByRole('button', { name: 'Continue' }).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('radio', { name: /British/ }).focus();
  await page.keyboard.press('Space');
  await page.getByRole('button', { name: 'Continue' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Your voice, your choice' })).toBeVisible();
  await page.getByLabel('I am 18 or older.').focus();
  await page.keyboard.press('Space');
  await page.getByRole('button', { name: 'Agree and continue' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: "Let's check your microphone" })).toBeVisible();
  await page.getByRole('button', { name: 'Skip for now' }).focus().catch(() => {});
  await page.getByRole('button', { name: 'Skip for now' }).press('Enter');
  await expect(page).toHaveURL(/\/today$/);
  out['/today'] = await tabThrough(page);
  for (const p of ['practice', 'progress', 'speak', 'reports', 'account', 'account/billing', 'account/privacy']) {
    await page.goto(`${APP}/${p}`);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    out[`/${p}`] = await tabThrough(page);
  }
  // route change through the nav: where does focus land?
  await page.goto(`${APP}/today`);
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Progress' }).focus();
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/\/progress$/);
  out['focus-after-route-change'] = await page.evaluate(() => `${document.activeElement?.tagName} ${(document.activeElement as HTMLElement)?.innerText?.slice(0, 40)}`);
  // drill: record with Space, Escape behaviour
  await page.goto(`${APP}/practice`);
  await page.getByRole('link', { name: /think \/ sink/ }).first().focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'think / sink' })).toBeVisible();
  out['/practice/:id'] = await tabThrough(page);
  // pricing: plan buttons and the billing dialog (if any)
  await page.goto(`${APP}/account/privacy`);
  out['dialogs'] = await page.evaluate(() => document.querySelectorAll('dialog,[role=dialog],[role=alertdialog]').length);
});
