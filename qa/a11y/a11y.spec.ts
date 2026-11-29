import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';

/**
 * WCAG 2.1 A/AA axe scan of every web/app route (mock mode) and every web/site page.
 * Findings are written to results/<project>.json (aggregated by report.mjs into report.md);
 * the signed-in test fails if any serious/critical violation is found (A11Y_NO_FAIL=1 only records).
 */
const APP = 'http://localhost:5190';
const SITE = 'http://localhost:4175';
const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'];

type Finding = { page: string; state: string; rule: string; impact: string; nodes: number; help: string; sample: string[] };
const findings: Finding[] = [];
const scanned: { page: string; state: string }[] = [];
const unreached: { page: string; reason: string }[] = [];

async function scan(page: Page, name: string, state = 'default') {
  await page.waitForLoadState('networkidle').catch(() => {});
  const r = await new AxeBuilder({ page }).withTags(TAGS).analyze();
  scanned.push({ page: name, state });
  for (const v of r.violations) {
    findings.push({
      page: name,
      state,
      rule: v.id,
      impact: v.impact ?? 'minor',
      nodes: v.nodes.length,
      help: v.help,
      sample: v.nodes.slice(0, 3).map((n) => `${n.target.join(' ')} :: ${(n.failureSummary ?? '').split('\n').slice(0, 2).join(' ').slice(0, 160)}`),
    });
  }
  // reflow: no horizontal scroll (WCAG 1.4.10)
  const [sw, cw] = await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.clientWidth]);
  if (sw > cw) findings.push({ page: name, state, rule: 'reflow-hscroll', impact: 'serious', nodes: 1, help: 'Page scrolls sideways (WCAG 1.4.10)', sample: [`scrollWidth ${sw} > clientWidth ${cw}`] });
}

async function attempt(name: string, fn: () => Promise<void>) {
  try {
    await fn();
  } catch (e) {
    unreached.push({ page: name, reason: String((e as Error).message).split('\n')[0] });
  }
}

test.afterAll(async ({}, info) => {
  mkdirSync('results', { recursive: true });
  writeFileSync(`results/${info.project.name}.json`, JSON.stringify({ project: info.project.name, scanned, unreached, findings }, null, 2));
});

test('web/site: every built page', async ({ page }) => {
  const paths: string[] = [];
  for (const loc of ['', 'zh-Hans/', 'zh-Hant/', 'ja/', 'ko/', 'vi/', 'hi/']) {
    for (const p of ['', 'pricing/', 'privacy/']) paths.push(`${loc}${p}`);
  }
  for (const p of paths) {
    await attempt(`site:/${p}`, async () => {
      await page.goto(`${SITE}/${p}`);
      await scan(page, `site:/${p}`);
    });
  }
  await attempt('site:/404', async () => {
    await page.goto(`${SITE}/does-not-exist`);
    await scan(page, 'site:/404');
  });
});

test('web/app: guest routes', async ({ page }) => {
  for (const p of ['welcome', 'signup', 'login', 'legal/privacy', 'legal/terms', 'pricing', 'no-such-page']) {
    await attempt(`app:/${p}`, async () => {
      await page.goto(`${APP}/${p}`);
      await scan(page, `app:/${p}`);
    });
  }
});

async function pick(page: Page, text: string) {
  await page.locator('label.opt', { hasText: text }).click();
}

test('web/app: signed-in routes', async ({ page }) => {
  await page.goto(`${APP}/`);
  await page.getByRole('link', { name: 'Get started' }).click();
  await page.getByLabel('Email').fill('qa@example.com');
  await page.getByLabel('Password').fill('correct-horse-battery-staple');
  await page.getByRole('button', { name: 'Continue' }).click();
  await attempt('app:/onboarding/language', async () => {
    await expect(page.getByRole('heading', { name: "What's your first language?" })).toBeVisible();
    await scan(page, 'app:/onboarding/language');
    await pick(page, '日本語');
    await page.getByRole('button', { name: 'Continue' }).click();
  });
  await attempt('app:/onboarding/goal', async () => {
    await scan(page, 'app:/onboarding/goal');
    await pick(page, 'Speaking at work');
    await pick(page, 'British (UK)');
    await page.getByRole('button', { name: 'Continue' }).click();
  });
  await attempt('app:/onboarding/consent', async () => {
    await expect(page.getByRole('heading', { name: 'Your voice, your choice' })).toBeVisible();
    await page.getByRole('button', { name: 'Agree and continue' }).click(); // age error state
    await scan(page, 'app:/onboarding/consent', 'age-error');
    await page.getByLabel('I am 18 or older.').check();
    await page.getByRole('button', { name: 'Agree and continue' }).click();
  });
  await attempt('app:/onboarding/mic', async () => {
    await expect(page.getByRole('heading', { name: "Let's check your microphone" })).toBeVisible();
    await scan(page, 'app:/onboarding/mic');
    await page.getByRole('button', { name: 'Start mic check' }).click();
    await expect(page.getByRole('meter', { name: 'Level' })).toBeVisible();
    await scan(page, 'app:/onboarding/mic', 'checking');
    const start = page.getByRole('button', { name: 'Start practicing' });
    if (await start.isEnabled({ timeout: 4000 }).catch(() => false)) await start.click();
    else await page.getByRole('button', { name: 'Skip for now' }).click();
    await expect(page).toHaveURL(/\/today$/);
  });
  await attempt('app:/today', () => scan(page, 'app:/today', 'first-run'));

  await attempt('app:/placement', async () => {
    await page.getByRole('link', { name: 'Start the 3-minute check' }).click();
    await expect(page).toHaveURL(/\/placement$/);
    await scan(page, 'app:/placement');
  });

  await attempt('app:/session/:id', async () => {
    await page.goto(`${APP}/today`);
    await page.getByRole('button', { name: /Skip, start a session|Start today's session/ }).first().click();
    await expect(page).toHaveURL(/\/session\/[0-9a-f-]+$/);
    await scan(page, 'app:/session/:id');
    const record = page.getByRole('button', { name: 'Record' });
    await record.focus();
    await page.keyboard.press('Space');
    const stop = page.getByRole('button', { name: 'Stop recording' });
    await expect(stop).toHaveAttribute('aria-pressed', 'true');
    await scan(page, 'app:/session/:id', 'recording');
    await page.waitForTimeout(1200);
    if (await stop.isVisible()) await stop.click();
    await page.waitForTimeout(2000);
    await scan(page, 'app:/session/:id', 'results');
    await page.getByRole('button', { name: /End/ }).first().click();
    await expect(page).toHaveURL(/\/summary$/, { timeout: 8000 });
    await scan(page, 'app:/session/:id/summary');
  });

  await attempt('app:/practice', async () => {
    await page.goto(`${APP}/practice`);
    await scan(page, 'app:/practice');
  });
  await attempt('app:/practice/:itemId', async () => {
    await page.getByRole('link', { name: /think \/ sink/ }).first().click();
    await expect(page.getByRole('heading', { name: 'think / sink' })).toBeVisible();
    await scan(page, 'app:/practice/:itemId');
    const record = page.getByRole('button', { name: 'Record' });
    await record.focus();
    await page.keyboard.press('Space');
    const stop = page.getByRole('button', { name: 'Stop recording' });
    await expect(stop).toHaveAttribute('aria-pressed', 'true');
    await page.waitForTimeout(1500);
    if (await stop.isVisible()) await stop.click();
    await expect(page).toHaveURL(/\/result\//, { timeout: 15_000 });
    await page.waitForTimeout(1500);
    await scan(page, 'app:/practice/:itemId/result/:attemptId');
  });

  for (const p of ['progress', 'speak', 'reports', 'account', 'account/billing', 'account/privacy', 'pricing']) {
    await attempt(`app:/${p}`, async () => {
      await page.goto(`${APP}/${p}`);
      await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
      await scan(page, `app:/${p}`, 'signed-in');
    });
  }

  await attempt('app:/speak/free/:itemId', async () => {
    await page.goto(`${APP}/speak`);
    await page.getByRole('link', { name: /Describe what is happening/ }).click();
    await expect(page.getByRole('img', { name: /cafe table/ })).toBeVisible();
    await scan(page, 'app:/speak/free/:itemId');
    await page.getByRole('button', { name: 'Record' }).click();
    await page.waitForTimeout(1500);
    await page.getByRole('button', { name: 'Stop recording' }).click();
    await expect(page.getByRole('heading', { name: 'Your answer' })).toBeVisible({ timeout: 15_000 });
    await scan(page, 'app:/speak/free/:itemId', 'result');
  });
  await attempt('app:/speak/conversation/:id', async () => {
    await page.goto(`${APP}/speak`);
    await page.getByRole('button', { name: 'Start conversation: Software job interview' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Software job interview' })).toBeVisible();
    await expect(page.getByTestId('conv-status')).toContainText('Your turn', { timeout: 10_000 });
    await scan(page, 'app:/speak/conversation/:id', 'first-turn');
    const record = page.getByRole('button', { name: 'Record' });
    await record.focus();
    await page.keyboard.press('Space');
    await page.waitForTimeout(1200);
    await page.getByRole('button', { name: 'Stop recording' }).click();
    await expect(page.getByTestId('turns').getByRole('listitem')).toHaveCount(3, { timeout: 10_000 });
    await scan(page, 'app:/speak/conversation/:id', 'with-turns');
    await page.getByRole('button', { name: 'End conversation' }).click();
    await expect(page.getByTestId('conversation-summary')).toBeVisible();
    await scan(page, 'app:/speak/conversation/:id', 'summary');
  });

  if (process.env.A11Y_NO_FAIL !== '1') {
    const bad = findings.filter((f) => f.impact === 'serious' || f.impact === 'critical');
    expect(bad.map((f) => `${f.page} [${f.state}] ${f.rule}`), 'serious/critical axe violations').toEqual([]);
  }
});
