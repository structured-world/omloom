import { defineConfig } from '@playwright/test';
export default defineConfig({
  testDir: './web/browser',
  // Every step waits for its event. The limits only end a run that hangs, so a busy machine must never reach them.
  timeout: 900_000,
  expect: { timeout: 300_000 },
  use: { browserName: 'chromium', headless: true },
  workers: 1,
  reporter: 'list',
});
