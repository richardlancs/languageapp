import type { CapacitorConfig } from '@capacitor/cli';

/**
 * The shells load the production build of web/app (web/app/dist), copied into each native project by
 * `cap sync`. Set CLEARSPEAK_APP_URL to load a hosted build instead (needed until the web app can
 * reach the API from the capacitor:// origin; see README.md, "Known gaps").
 */
const hosted = process.env.CLEARSPEAK_APP_URL;

const config: CapacitorConfig = {
  appId: 'app.clearspeak.mobile',
  appName: 'ClearSpeak',
  webDir: '../web/app/dist',
  server: hosted ? { url: hosted, cleartext: false } : { androidScheme: 'https' },
  ios: { contentInset: 'always' },
  plugins: {
    // iconColor = --color-primary (Ultramarine) in web/design/tokens.json
    LocalNotifications: { smallIcon: 'ic_stat_clearspeak', iconColor: '#2F3BD6' },
  },
};

export default config;
