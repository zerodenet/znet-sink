import { test, expect } from '@playwright/test';

test('a direct group result is not replaced by its older failed member', async ({page}) => {
  await page.goto('/?panel=nodes&node-recovery&direct-success');
  const auto = page.locator('.grid-card-wrap').filter({has: page.getByText('auto', {exact:true})});
  await expect(auto.locator('.grid-delay')).toContainText('139');
  await expect(auto.locator('.grid-delay')).not.toHaveAttribute('data-delay-level', 'dead');
});

for (const view of ['grid', 'list']) test(`probe age advances and missed recovery is reconciled in ${view}`, async ({page}) => {
  await page.clock.install();
  await page.goto('/?panel=nodes&node-recovery');
  if (view === 'list') await page.getByTitle('列表视图').click();
  const card = page.locator(view === 'grid' ? '.grid-card-wrap' : '.node-row').first();
  const delayBadge = card.locator(view === 'grid' ? '.grid-delay' : '.delay-pill');
  await expect(delayBadge).toHaveAttribute('data-delay-level', 'dead');
  await expect(delayBadge).toContainText('--');
  await page.clock.runFor(70_000);
  await expect(card).toContainText('1分钟前');
  await expect(card).not.toContainText('刚刚');
  // The host has recovered, but no advisory event reached the page.
  await page.evaluate(() => window.dispatchEvent(new Event('fixture-node-recovered')));
  await page.clock.runFor(30_000);
  await expect(delayBadge).not.toHaveAttribute('data-delay-level', 'dead');
  await expect(card).toContainText('180');
  await page.screenshot({ path: test.info().outputPath(`recovered-${view}.png`), fullPage: true });
});
