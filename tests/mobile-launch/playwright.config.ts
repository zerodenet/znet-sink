import { defineConfig } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import browserFixtures from '../../playwright.config';

const baseURL = 'http://127.0.0.1:4258';

// Keep the browser-fixture settings, but boot the production SvelteKit entry
// at / with a mock Tauri bridge. The standalone Vite fixtures do not run app.html.
export default defineConfig({
  ...browserFixtures,
  testDir: '.',
  outputDir: '../../test-results/mobile-launch-regression',
  reporter: [['list'], ['html', { outputFolder: '../../playwright-report/mobile-launch', open: 'never' }]],
  use: { ...browserFixtures.use, baseURL, viewport: { width: 390, height: 844 } },
  webServer: {
    command: 'pnpm exec vite --host 127.0.0.1 --port 4258 --strictPort',
    cwd: fileURLToPath(new URL('../../', import.meta.url)),
    url: baseURL,
    reuseExistingServer: process.env.PLAYWRIGHT_REUSE_SERVER === '1',
    timeout: 120000,
  },
});
