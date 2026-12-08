// Browser suites (plan P2.4 and §6): screenshots and axe checks of the design-system gallery,
// and of every screen at the Appendix D checkpoints against real scratch daemons.
//
//   pnpm test:ui                      both suites, compared with the approved baselines
//   pnpm test:ui --project ds         the gallery only (no daemon needed)
//   pnpm test:ui --update-snapshots   write new baselines (then review them before committing)
//
// The browser is the installed Google Chrome (PW_CHANNEL picks another channel, such as
// `msedge`, or `chromium` after `npx playwright install chromium`). Baselines carry the
// platform in their name: text renders differently on Windows and macOS.

import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: 'e2e',
  outputDir: 'e2e/.results',
  snapshotPathTemplate: '{testDir}/__screenshots__/{testFileName}/{arg}-{platform}{ext}',
  // One file per office: its tests share the daemon its `beforeAll` starts.
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  workers: process.env.CI ? 2 : undefined,
  reporter: [['list'], ['html', { open: 'never', outputFolder: 'e2e/.report' }]],
  // A cold Vite server compiles each screen on its first visit.
  timeout: 90_000,
  expect: {
    timeout: 15_000,
    toHaveScreenshot: { animations: 'disabled', caret: 'hide', scale: 'css' },
  },
  use: {
    baseURL: 'http://localhost:1420',
    channel: process.env.PW_CHANNEL || 'chrome',
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 1,
    locale: 'en-US',
    colorScheme: 'light',
    trace: 'retain-on-failure',
  },
  projects: [
    { name: 'ds', testDir: 'e2e/ds' },
    { name: 'screens', testDir: 'e2e/screens' },
  ],
  // The daemon accepts the dev server's origin only on port 1420 (`--dev`).
  webServer: {
    command: 'pnpm dev',
    url: 'http://localhost:1420',
    reuseExistingServer: !process.env.CI,
    timeout: 120_000,
  },
});
