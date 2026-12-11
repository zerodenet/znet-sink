import { defineConfig } from '@playwright/test';
export default defineConfig({
  testDir: './tests/client-entry',
  workers: 1,
  use: { baseURL: 'http://127.0.0.1:4188', viewport: { width: 1090, height: 760 },
    launchOptions: { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE },
    trace: 'retain-on-failure', screenshot: 'only-on-failure' },
  webServer: { command: 'pnpm exec vite --host 127.0.0.1 --port 4188 --strictPort',
    url: 'http://127.0.0.1:4188', reuseExistingServer: process.env.PLAYWRIGHT_REUSE_SERVER === '1', timeout: 120_000 },
});
