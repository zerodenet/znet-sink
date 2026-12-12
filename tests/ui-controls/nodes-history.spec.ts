import { test, expect } from '@playwright/test';

test('latency history stays open across the list gap and closes when its row is filtered out', async ({ page }) => {
  await page.goto('/?panel=nodes&layout=compact&card-contents');
  await page.getByTitle('列表视图').click();
  const row = page.locator('.delay-wrap').first();
  const tooltip = page.locator('.delay-portal-popover');
  await row.hover();
  await expect(tooltip).toBeVisible();
  // Cross the gap between the timestamp and the portal before the grace period expires.
  await page.clock.install();
  await row.dispatchEvent('mouseleave');
  await page.clock.runFor(60);
  expect(await tooltip.count()).toBe(1);
  await page.locator('.popover-anchor').dispatchEvent('mouseenter');
  await page.clock.runFor(350);
  expect(await tooltip.count()).toBe(1);
  await page.getByPlaceholder('搜索节点').fill('missing-node');
  await expect(row).toHaveCount(0);
  await expect(tooltip).toHaveCount(0);
});

test('switching latency histories at the window edge keeps the active card and chart aligned', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.addInitScript(() => window.addEventListener('error', e => console.error('window.error', e.message)));
  page.on('console', message => {
    if (message.text().startsWith('window.error')) errors.push(message.text());
  });
  await page.goto('/?panel=nodes&layout=compact&card-contents&long-target');
  const triggers = page.locator('.grid-history-trigger');
  const history = page.locator('.delay-portal-popover');
  await triggers.nth(2).hover();
  await expect(history).toBeVisible();
  await history.getByTitle('切换列表').click();
  await expect(history.locator('.delay-list-item')).toBeVisible();
  await triggers.nth(5).dispatchEvent('mouseenter');
  await expect(history.locator('.sparkline')).toBeVisible();
  await expect(history.locator('.popover-stats-target')).toContainText('高速线路');
  await expect.poll(async () => history.evaluate(el => el.getBoundingClientRect().right <= innerWidth)).toBe(true);
  await triggers.nth(5).dispatchEvent('mouseleave');
  await expect(history).toHaveCount(0);
  expect(errors).toEqual([]);
});
