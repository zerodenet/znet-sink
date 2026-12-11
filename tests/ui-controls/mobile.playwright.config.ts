import { defineConfig } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import base, { uiBrowserCommand, uiBrowserOrigin } from '../../playwright.config';
export default defineConfig({
  ...base,
  testDir: fileURLToPath(new URL('./', import.meta.url)),
  testMatch: 'mobile-*.spec.ts',
  webServer: { command: uiBrowserCommand, url: uiBrowserOrigin, timeout: 120000, cwd: fileURLToPath(new URL('../../', import.meta.url)), reuseExistingServer: !process.env.CI },
  projects: [{ name: 'chromium', use: {
    browserName: 'chromium',
    launchOptions: { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE },
  } }],
});
