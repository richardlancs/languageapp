import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { noHScroll, signUpAndOnboard, speak } from './helpers';

/** Phase 4: installable PWA, offline drills with a queue, reminders. Runs against the mocks. */

async function swReady(page: Page) {
  await page.evaluate(async () => {
    const reg = await navigator.serviceWorker.ready;
    if (!navigator.serviceWorker.controller) await new Promise<void>((r) => navigator.serviceWorker.addEventListener('controllerchange', () => r(), { once: true }));
    return reg.active?.state;
  });
}

test('installable: manifest, icons and an active service worker', async ({ page }) => {
  await page.goto('/welcome');
  const manifest = await (await page.request.get('/manifest.webmanifest')).json();
  expect(manifest).toMatchObject({ display: 'standalone', theme_color: '#2F3BD6', start_url: '/today' });
  const sizes = manifest.icons.map((i: { sizes: string }) => i.sizes);
  expect(sizes).toEqual(expect.arrayContaining(['192x192', '512x512']));
  for (const i of manifest.icons) expect((await page.request.get(i.src)).ok(), i.src).toBe(true);
  await swReady(page);
  const cached = await page.evaluate(async () => (await caches.keys()).length);
  expect(cached).toBeGreaterThan(0);
});

test('offline drill -> queue -> reconnect -> server results', async ({ page, context, browserName }) => {
  await signUpAndOnboard(page);
  await swReady(page);

  // Save the pack (the app also does this on its own once signed in).
  await page.goto('/offline');
  await page.getByRole('button', { name: 'Save drills for offline' }).click();
  await expect(page.getByText('3 drills saved (version 1).')).toBeVisible();
  // One more load so the worker has the whole shell, then go offline.
  await page.reload();
  await swReady(page);
  await expect(page.getByText('3 drills saved (version 1).')).toBeVisible();

  await context.setOffline(true);
  await page.reload();
  await expect(page.getByTestId('net-status')).toHaveText('You are offline.');
  await expect(page.getByText('3 drills saved (version 1).')).toBeVisible();
  await expect(page.getByRole('status').filter({ hasText: 'You are offline.' }).first()).toBeVisible();
  await noHScroll(page);

  await page.getByRole('link', { name: /think \/ sink/ }).click();
  await expect(page.getByRole('heading', { name: 'think / sink' })).toBeVisible();
  await speak(page);
  const first = page.getByTestId('first-pass');
  await expect(first).toContainText('first pass');
  await expect(first).toContainText('re-check');
  await expect(first).not.toContainText('out of 100'); // no score is invented offline
  await noHScroll(page);

  await page.getByRole('link', { name: 'Back to offline drills' }).click();
  const queue = page.getByTestId('offline-queue');
  await expect(queue.locator('li')).toHaveCount(1);
  await expect(queue.locator('li').first()).toHaveAttribute('data-status', 'queued');
  expect(await page.evaluate(() => indexedDB.databases().then((d) => d.some((x) => x.name === 'clearspeak-offline')))).toBe(true);

  await context.setOffline(false);
  // Playwright's Firefox turns navigator.onLine back to true but fires no 'online' event, which a real
  // browser does on reconnect and the app listens for (useOnline). Fire it as the browser would.
  if (browserName === 'firefox') await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect(queue.locator('li').first()).toHaveAttribute('data-status', 'scored', { timeout: 20_000 });
  await expect(queue.locator('li').first()).toContainText(/Score \d+/);

  const batches = await (await page.request.get('/__mock/batches')).json();
  expect(batches).toHaveLength(1);
  expect(batches[0].audio_parts).toHaveLength(1);
});

test('reminders: opt in, register a Web Push device, change the time, opt out', async ({ page, context }) => {
  await context.addInitScript(() => {
    const sub = { endpoint: 'https://push.example.test/abc', keys: { p256dh: 'p', auth: 'a' } };
    const fake = {
      subscribe: async () => ({ endpoint: sub.endpoint, toJSON: () => sub, unsubscribe: async () => true }),
      getSubscription: async () => null,
    };
    Object.defineProperty(ServiceWorkerRegistration.prototype, 'pushManager', { configurable: true, get: () => fake });
    if (!('PushManager' in window)) Object.defineProperty(window, 'PushManager', { value: function PushManager() {}, configurable: true });
    if (!('Notification' in window)) Object.defineProperty(window, 'Notification', { value: function Notification() {}, configurable: true });
    (window.Notification as unknown as { requestPermission: () => Promise<string> }).requestPermission = async () => 'granted';
  });
  await signUpAndOnboard(page);
  await page.getByRole('link', { name: 'Account' }).click();
  const toggle = page.getByRole('switch', { name: 'Remind me to practice' });
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
  const devices = async () => (await (await page.request.get('/__mock/devices')).json()) as Record<string, unknown>[];

  const reminders = async () => (await page.request.get('/__mock/reminders')).json() as Promise<{ enabled: boolean; local_time: string }>;

  const register = page.waitForRequest((r) => r.url().endsWith('/v1/devices') && r.method() === 'POST');
  await toggle.click();
  const body = (await register).postDataJSON();
  expect(body).toMatchObject({ platform: 'web', web_push_subscription: { endpoint: 'https://push.example.test/abc' } });
  expect(body.time_zone).toBeTruthy();
  expect(body.locale).toBe('en');
  await expect(page.getByText('Reminders are on.')).toBeVisible();
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  expect(await devices()).toHaveLength(1);
  expect(await reminders()).toEqual({ enabled: true, local_time: '19:00' });

  const time = page.getByLabel('Reminder time');
  await time.fill('07:30');
  await time.blur();
  await expect.poll(async () => (await reminders()).local_time).toBe('07:30');
  expect(await devices()).toHaveLength(1);
  await noHScroll(page);

  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
  await expect.poll(async () => (await devices()).length).toBe(0);
  expect((await reminders()).enabled).toBe(false);
});
