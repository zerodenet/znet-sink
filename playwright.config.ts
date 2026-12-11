import { defineConfig } from '@playwright/test';
export const uiBrowserPort = Number(process.env.PLAYWRIGHT_UI_PORT ?? 4177);
export const uiBrowserOrigin = `http://127.0.0.1:${uiBrowserPort}`;
export const uiBrowserCommand = `pnpm exec svelte-kit sync && pnpm exec vite --config tests/ui-controls/vite.config.ts --port ${uiBrowserPort} --strictPort`;
export default defineConfig({
  testDir: './tests/ui-controls',
  testMatch: '*.spec.ts',
  workers: 1,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: [['list'], ['html', { open: 'never' }]],
  use: { baseURL: uiBrowserOrigin, viewport: { width: 900, height: 650 }, actionTimeout: 10000, trace: 'retain-on-failure', screenshot: 'only-on-failure' },
  projects: [ { name: 'chromium', use: { browserName: 'chromium', channel: process.env.PLAYWRIGHT_CHROMIUM_CHANNEL, launchOptions: { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE } } }, { name: 'webkit', use: { browserName: 'webkit' } } ],
  webServer: { command: uiBrowserCommand, url: uiBrowserOrigin, reuseExistingServer: process.env.PLAYWRIGHT_REUSE_SERVER === '1', timeout: 120000 },
});
