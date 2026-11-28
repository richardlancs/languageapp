import { defineConfig, devices } from '@playwright/test';

/**
 * axe scan. App: Prism + mock Vite plugin from web/app (ports 5190/4020, away from web/app's own e2e ports).
 * Site: static build of web/site served by serve-site.mjs on :4175. Chrome (installed, channel "chrome") only.
 * Requires `pnpm install` in web/app first (Prism and Vite live there).
 */
const APP_PORT = 5190;
const PRISM_PORT = 4020;
const SITE_PORT = 4175;
const fakeMedia = ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required'];
const chrome = { ...devices['Desktop Chrome'], channel: 'chrome' as const, launchOptions: { args: fakeMedia } };

export default defineConfig({
  testDir: '.',
  testMatch: /.*\.spec\.ts/,
  timeout: 180_000,
  workers: 1,
  fullyParallel: false,
  reporter: [['list']],
  use: { trace: 'off', permissions: ['microphone'] },
  projects: [
    { name: 'desktop', use: { ...chrome, viewport: { width: 1280, height: 800 } } },
    { name: '360', use: { ...chrome, viewport: { width: 360, height: 780 }, isMobile: true, hasTouch: true } },
  ],
  webServer: [
    {
      command: `./node_modules/.bin/prism mock ../../openapi/openapi.yaml -h 127.0.0.1 -p ${PRISM_PORT}`,
      cwd: '../../web/app',
      url: `http://127.0.0.1:${PRISM_PORT}/v1/items`,
      stdout: 'ignore',
      reuseExistingServer: true,
      timeout: 60_000,
    },
    {
      command: `./node_modules/.bin/vite --port ${APP_PORT}`,
      cwd: '../../web/app',
      url: `http://localhost:${APP_PORT}`,
      env: { MOCK: '1', MOCK_PRISM_URL: `http://127.0.0.1:${PRISM_PORT}` },
      reuseExistingServer: true,
      timeout: 60_000,
    },
    {
      command: `node serve-site.mjs ${SITE_PORT}`,
      url: `http://localhost:${SITE_PORT}/`,
      reuseExistingServer: true,
      timeout: 60_000,
    },
  ],
});
export { APP_PORT, SITE_PORT };
