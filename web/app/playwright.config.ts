import { mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { defineConfig, devices, type PlaywrightTestConfig } from '@playwright/test';
import { TAKE_WAV } from './e2e/real/fixture';

const MOCK_PORT = 5180;
const REAL_PORT = 5181;
const PRISM_PORT = 4010;
const REAL = process.env.E2E_REAL === '1';
const fakeMedia = ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required', '--mute-audio'];

/**
 * Mock projects (default): Prism + the WebSocket stub, Chrome desktop and 360 px.
 * Real project (E2E_REAL=1): Vite without mocks on :5181 proxying to the api-gateway at
 * VITE_API_URL (default http://localhost:8080), which must already be running with scoring.
 * Chromium is the installed Google Chrome (channel "chrome"); Firefox and WebKit use Playwright's builds.
 */
// PW_CHROMIUM_PATH: run the Chrome projects on a Chromium binary instead of installed Google Chrome
// (CI containers and cloud dev boxes that ship Chromium only).
const chromium = (args: string[]) =>
  process.env.PW_CHROMIUM_PATH ? { launchOptions: { executablePath: process.env.PW_CHROMIUM_PATH, args } } : { channel: 'chrome' as const, launchOptions: { args } };
const mockUse = (port: number) => ({ baseURL: `http://localhost:${port}` });
const phone = { width: 360, height: 780 };
// Firefox creates ~/Library/Application Support/Firefox before it reads -profile. Where macOS privacy
// protection denies that (seen on macOS 27 when run from an app's process tree) it exits with "Could not
// find profile folder" and every Firefox test fails to launch. MOZ_APP_DATA moves that folder to temp.
const firefoxAppData = join(tmpdir(), 'clearspeak-pw-firefox');
mkdirSync(firefoxAppData, { recursive: true });
const firefoxMic = {
  firefoxUserPrefs: { 'media.navigator.streams.fake': true, 'media.navigator.permission.disabled': true, 'media.volume_scale': '0.0' },
  env: { ...process.env, MOZ_APP_DATA: firefoxAppData },
};
// Firefox and WebKit run the same mock specs at desktop size and at 360 px. WebKit has no fake
// microphone switch: e2e/mock/fixtures.ts stubs getUserMedia on every non-Chromium page.
const engines: PlaywrightTestConfig['projects'] = [
  { name: 'firefox', testDir: './e2e/mock', use: { ...devices['Desktop Firefox'], ...mockUse(MOCK_PORT), launchOptions: firefoxMic } },
  { name: 'firefox-mobile', testDir: './e2e/mock', use: { ...devices['Desktop Firefox'], ...mockUse(MOCK_PORT), viewport: phone, launchOptions: firefoxMic } },
  { name: 'webkit', testDir: './e2e/mock', use: { ...devices['Desktop Safari'], ...mockUse(MOCK_PORT), permissions: ['microphone'] } },
  { name: 'webkit-mobile', testDir: './e2e/mock', use: { ...devices['Desktop Safari'], ...mockUse(MOCK_PORT), viewport: phone, permissions: ['microphone'] } },
];

export default defineConfig({
  testDir: './e2e',
  timeout: 60_000,
  fullyParallel: false,
  workers: 1,
  reporter: [['list']],
  globalSetup: './e2e/real/global-setup.ts',
  // Firefox rejects the 'microphone' permission name, so it is granted per project (Chromium, WebKit).
  use: { trace: 'off' },
  projects: REAL
    ? [
        {
          name: 'real-chrome',
          testDir: './e2e/real',
          use: {
            ...devices['Desktop Chrome'],
            channel: 'chrome',
            permissions: ['microphone'],
            baseURL: `http://localhost:${REAL_PORT}`,
            launchOptions: { args: [...fakeMedia, `--use-file-for-fake-audio-capture=${TAKE_WAV}`] },
          },
        },
      ]
    : [
        { name: 'chrome', testDir: './e2e/mock', use: { ...devices['Desktop Chrome'], ...mockUse(MOCK_PORT), ...chromium(fakeMedia), permissions: ['microphone'] } },
        {
          name: 'chrome-mobile',
          testDir: './e2e/mock',
          use: { ...devices['Pixel 7'], ...mockUse(MOCK_PORT), ...chromium(fakeMedia), permissions: ['microphone'], viewport: { width: 360, height: 780 } },
        },
        ...engines,
      ],
  webServer: REAL
    ? [
        {
          command: `./node_modules/.bin/vite --port ${REAL_PORT}`,
          url: `http://localhost:${REAL_PORT}`,
          env: { MOCK: '0', VITE_API_URL: process.env.VITE_API_URL ?? 'http://localhost:8080' },
          reuseExistingServer: !process.env.CI,
          gracefulShutdown: { signal: 'SIGTERM', timeout: 3000 },
          timeout: 60_000,
        },
      ]
    : [
        {
          command: `./node_modules/.bin/prism mock ../../openapi/openapi.yaml -h 127.0.0.1 -p ${PRISM_PORT}`,
          // Prism answers 401 without a session, which still means it is up.
          url: `http://127.0.0.1:${PRISM_PORT}/v1/items`,
          reuseExistingServer: !process.env.CI,
          stdout: 'ignore',
          gracefulShutdown: { signal: 'SIGTERM', timeout: 3000 },
          timeout: 60_000,
        },
        {
          command: `./node_modules/.bin/vite --port ${MOCK_PORT}`,
          url: `http://localhost:${MOCK_PORT}`,
          env: {
            MOCK: '1',
            MOCK_PRISM_URL: `http://127.0.0.1:${PRISM_PORT}`,
            VITE_ENABLE_SW: '1',
          },
          reuseExistingServer: !process.env.CI,
          gracefulShutdown: { signal: 'SIGTERM', timeout: 3000 },
          timeout: 60_000,
        },
      ],
});
