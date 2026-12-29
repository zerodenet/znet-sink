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

for (const [view,theme,width,height] of [['grid','light',1200,800],['list','dark',900,650]] as const) {
  test(`open history follows the actual shared exit after a missed event in ${view}`, async ({page},testInfo) => {
    await page.setViewportSize({width,height});
    await page.goto(`/?panel=nodes&shared-probes&theme=${theme}`);
    if (view==='list') await page.getByTitle('列表视图').click();
    const row = page.locator(view==='grid'?'.grid-card-wrap':'.node-row').first();
    await expect(row.locator('.actual-target')).toHaveCount(0);
    await row.locator(view==='grid'?'.grid-history-trigger':'.delay-wrap').hover();
    const popover = page.locator('.delay-portal-popover');
    await expect(popover).toContainText('150ms');
    await expect(popover).toContainText('2分钟前');
    await expect(popover.locator('.popover-stats-target')).toContainText('出口');
    await expect(popover.locator('.popover-stats-target')).toContainText('A');
    await page.evaluate(() => {
      window.dispatchEvent(new Event('fixture-node-recovered'));
      window.dispatchEvent(new Event('focus'));
    });
    await expect(row).toContainText('刚刚');
    await expect(popover).toContainText('80ms');
    await expect(popover).toContainText('刚刚');
    await expect(popover.locator('.popover-stats-target')).toContainText('出口');
    await expect(popover.locator('.popover-stats-target')).toContainText('B');
    await page.screenshot({path:testInfo.outputPath('exit.png')});
    await page.locator('.group-name[title="auto"]').click();
    await expect(page.locator('.decision-note')).toHaveCount(0);
    await expect(page.getByText(/未参与比较的节点/)).toHaveCount(0);
    await expect(page.getByText(/容差 \d+ ms/)).toHaveCount(0);
    await page.screenshot({path:testInfo.outputPath('auto-group-clean.png')});
  });
}

for (const [view, theme, width, height] of [
  ['grid', 'light', 1200, 800],
  ['grid', 'dark', 900, 650],
  ['list', 'light', 1200, 800],
  ['list', 'dark', 900, 650],
] as const) {
  test(`nested policy cards stay clean and reveal actual exit in history popover in ${view} (${theme})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=nodes&shared-probes&long-exit&theme=${theme}`);
    if (view === 'list') await page.getByTitle('列表视图').click();

    const row = page.locator(view === 'grid' ? '.grid-card-wrap' : '.node-row').first();
    await expect(row.locator('.actual-target')).toHaveCount(0);
    await expect(row).not.toContainText('出口');

    await row.locator(view === 'grid' ? '.grid-history-trigger' : '.delay-wrap').hover();
    const popover = page.locator('.delay-portal-popover');
    await expect(popover).toBeVisible();
    await expect(popover.locator('.popover-stats-target')).toContainText('出口');
    await expect(popover.locator('.popover-stats-target')).toContainText('日本 SS [0x01] [IX]');
    await expect(popover.locator('.popover-target-flag.fi-jp')).toBeVisible();

    await page.screenshot({ path: testInfo.outputPath(`nodes-clean-${view}-${theme}.png`) });
  });
}
