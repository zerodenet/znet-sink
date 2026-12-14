// Temporary: capture mobile-v2 preview screenshots from the ui-controls fixture harness.
import { chromium } from '@playwright/test';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';

const base = 'http://127.0.0.1:4177/mobile-v2-ui-polish.html';
const outDir = process.argv[2] ?? '/tmp/mobile-v2-previews';

const views = [
  'add-sheet',
  'import-link',
  'nodes',
  'connections',
  'settings',
  'tun',
  'advanced',
  'client-update',
  'bottom-nav',
  'app-bypass',
  'connection-animation-settings',
  'shell-toast',
];

const dark = process.env.CAPTURE_DARK === '1';

await mkdir(outDir, { recursive: true });
const browser = await chromium.launch({
  executablePath:
    process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE ??
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
});
const context = await browser.newContext({
  viewport: { width: 390, height: 844 },
  deviceScaleFactor: 2,
  isMobile: true,
  hasTouch: true,
  colorScheme: dark ? 'dark' : 'light',
});
const page = await context.newPage();
const failures = [];

for (const view of views) {
  const url = `${base}?view=${view}`;
  await page
    .goto(url, { waitUntil: 'domcontentloaded', timeout: 15000 })
    .catch((error) => failures.push(`${view}: goto ${error.message.split('\n')[0]}`));
  await page.waitForTimeout(1200);
  const errorText = await page
    .locator('text=/Cannot read|is not a function|undefined is not|Error:/')
    .first()
    .textContent()
    .catch(() => null);
  if (errorText) failures.push(`${view}: ${errorText.trim().slice(0, 120)}`);
  const file = path.join(outDir, `${dark ? 'dark-' : ''}${view}.png`);
  await page.screenshot({ path: file, fullPage: true });
}

const manifest = {
  capturedAt: new Date().toISOString(),
  viewport: '390x844@2x',
  scheme: dark ? 'dark' : 'light',
  views: views.map((view) => ({ view, file: `${dark ? 'dark-' : ''}${view}.png` })),
  failures,
};
await writeFile(path.join(outDir, 'manifest.json'), JSON.stringify(manifest, null, 2));
await browser.close();
console.log(JSON.stringify(manifest, null, 2));