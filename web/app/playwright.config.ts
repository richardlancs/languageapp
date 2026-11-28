import { defineConfig, devices } from '@playwright/test';

const PORT = 5180;
const PRISM_PORT = 4010;
const fakeMedia = ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required'];

/**
 * Chromium runs through the locally installed Google Chrome (channel "chrome"), so no browser
 * download is needed. Firefox and WebKit run only when PW_ALL_BROWSERS=1 and their Playwright
 * builds are installed (`pnpm exec playwright install firefox webkit`).
 */
const extra = process.env.PW_ALL_BROWSERS === '1'
  ? [
      {
        name: 'firefox',
        use: {
          ...devices['Desktop Firefox'],
          launchOptions: { firefoxUserPrefs: { 'media.navigator.streams.fake': true, 'media.navigator.permission.disabled': true } },
        },
      },
      { name: 'webkit', use: { ...devices['Desktop Safari'] } },
    ]
  : [];

export default defineConfig({
  testDir: './e2e',
  timeout: 60_000,
  fullyParallel: false,
  workers: 1,
  reporter: [['list']],
  use: {
    baseURL: `http://localhost:${PORT}`,
    trace: 'off',
    permissions: ['microphone'],
  },
  projects: [
    { name: 'chrome', use: { ...devices['Desktop Chrome'], channel: 'chrome', launchOptions: { args: fakeMedia } } },
    { name: 'chrome-mobile', use: { ...devices['Pixel 7'], channel: 'chrome', viewport: { width: 360, height: 780 }, launchOptions: { args: fakeMedia } } },
    ...extra,
  ],
  webServer: [
    {
      command: `./node_modules/.bin/prism mock ../../openapi/openapi.yaml -h 127.0.0.1 -p ${PRISM_PORT}`,
      url: `http://127.0.0.1:${PRISM_PORT}/v1/items`,
      // Prism answers 401 without a session, which still means it is up.
      reuseExistingServer: true,
      timeout: 60_000,
      stdout: 'ignore',
      gracefulShutdown: { signal: 'SIGTERM', timeout: 3000 },
    },
    {
      command: `./node_modules/.bin/vite --port ${PORT}`,
      url: `http://localhost:${PORT}`,
      gracefulShutdown: { signal: 'SIGTERM', timeout: 3000 },
      env: { MOCK: '1', MOCK_PRISM_URL: `http://127.0.0.1:${PRISM_PORT}` },
      reuseExistingServer: !process.env.CI,
      timeout: 60_000,
    },
  ],
});
