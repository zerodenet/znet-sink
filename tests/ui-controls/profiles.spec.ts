import { test, expect } from '@playwright/test';

test('profile toolbar keeps desktop actions on one row at the normal compact window width', async ({ page }) => {
  await page.setViewportSize({ width: 625, height: 650 });
  await page.goto('/?panel=profiles');
  const toolbar = page.getByRole('group', { name: '配置管理' });
  await expect(toolbar).toBeVisible();
  await expect(toolbar.getByRole('heading')).toHaveCount(0);

  const search = toolbar.getByRole('textbox', { name: '搜索配置' });
  const actions = toolbar.getByRole('button');
  await expect(actions).toHaveCount(3);
  const searchBox = await search.boundingBox();
  expect(searchBox).not.toBeNull();
  for (const action of await actions.all()) {
    await expect(action).toHaveText('');
    const box = await action.boundingBox();
    expect(box!.y).toBe(searchBox!.y);
    expect(box!.x).toBeGreaterThanOrEqual(searchBox!.x + searchBox!.width);
    expect(box!.x + box!.width).toBeLessThanOrEqual(625);
  }
  await expect(page.locator('.profiles-root')).not.toHaveCSS('overflow-x', 'scroll');
});

for (const width of [900, 625, 375]) {
  test(`profile search reserves icon space at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 500 });
    await page.goto('/?panel=profiles');
    const input = page.getByRole('textbox', { name: '搜索配置' });
    await expect(input).toBeVisible();
    const icon = page.locator('.toolbar-search .search-icon');
    const bounds = await input.boundingBox();
    const iconBounds = await icon.boundingBox();
    const padding = await input.evaluate(el => parseFloat(getComputedStyle(el).paddingLeft));
    expect(bounds!.x + padding).toBeGreaterThan(iconBounds!.x + iconBounds!.width + 3);
    await input.fill('狗梯');
    expect(bounds!.x + bounds!.width).toBeLessThanOrEqual(width);
  });
}

for (const [width, height, theme] of [
  [625, 650, 'light'],
  [900, 650, 'light'],
  [900, 650, 'dark'],
  [1200, 800, 'light'],
] as const) {
  test(`C5 single profile card stays capped width & left-aligned at ${width}x${height} (${theme})`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=profiles&profile-count=1&theme=${theme}`);
    const list = page.locator('.config-list');
    const cards = list.getByRole('article');
    await expect(cards).toHaveCount(1);

    const listBox = (await list.boundingBox())!;
    const cardBox = (await cards.first().boundingBox())!;
    expect(cardBox.x - listBox.x).toBeLessThanOrEqual(4);
    if (width >= 900) {
      expect(cardBox.width).toBeLessThanOrEqual(345);
      expect(cardBox.width).toBeGreaterThanOrEqual(270);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);

    // Low-frequency delete lives in "更多配置操作", not directly on the card
    await expect(cards.first().getByRole('button', { name: '删除配置' })).toHaveCount(0);
    await cards.first().getByRole('button', { name: '更多配置操作' }).click();
    const detailDialog = page.getByRole('dialog');
    await expect(detailDialog.getByRole('button', { name: '删除配置' })).toBeVisible();
    await page.keyboard.press('Escape');

    if (width === 1200 || (width === 900 && theme === 'dark')) {
      await page.screenshot({
        path: testInfo.outputPath(`c5-single-card-${width}-${theme}.png`),
        animations: 'disabled',
      });
    }
  });
}

test('C5 2-card and 20-card layouts keep clean status chips, local card omission, and zero overflow', async ({
  page,
}, testInfo) => {
  // 2 cards at 1200px: subscription card has quota, local card omits quota & expiry
  await page.setViewportSize({ width: 1200, height: 800 });
  await page.goto('/?panel=profiles&profile-count=2&theme=light');
  const twoCards = page.locator('.config-list').getByRole('article');
  await expect(twoCards).toHaveCount(2);
  const subCard = twoCards.nth(0);
  const localCard = twoCards.nth(1);
  await expect(subCard.locator('.quota')).toHaveCount(1);
  await expect(localCard.locator('.quota')).toHaveCount(0);
  await expect(localCard).not.toContainText('到期');
  expect((await subCard.boundingBox())!.width).toBeLessThanOrEqual(345);
  expect((await localCard.boundingBox())!.width).toBeLessThanOrEqual(345);

  // 20 cards at 900px dark: distinct pending/expired/error chips & smooth scrolling
  await page.setViewportSize({ width: 900, height: 650 });
  await page.goto('/?panel=profiles&profile-count=20&theme=dark');
  const twentyCards = page.locator('.config-list').getByRole('article');
  await expect(twentyCards).toHaveCount(20);
  await expect(page.getByRole('article', { name: '配置 已到期专线订阅' })).toContainText('已到期');
  await expect(page.getByRole('article', { name: '配置 更新失败订阅源' })).toContainText('更新失败');
  await expect(page.getByRole('article', { name: '配置 待拉取新订阅' })).toContainText('待更新');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(900);
  const scrolled = await page.locator('.list-shell').evaluate((el) => {
    el.scrollTop = 400;
    return el.scrollTop;
  });
  expect(scrolled).toBeGreaterThan(100);
  await page.screenshot({
    path: testInfo.outputPath('c5-twenty-cards-900-dark.png'),
    animations: 'disabled',
  });
});

test('subscription failure stays with the affected card across filters and search and avoids duplicate dialog alerts', async ({page}, testInfo) => {
  await page.goto('/?panel=profiles&profile-count=2&mode=sync-rejected');
  const card = page.getByRole('article').filter({hasText:'日常网络配置'});
  await card.getByRole('button', {name:'更新订阅',exact:true}).click();
  const alert = card.getByRole('alert');
  await expect(alert.locator('.notice-body')).toContainText('未能应用配置');
  await expect(alert.locator('.notice-body')).not.toContainText('Receive: Io');
  await expect(alert.locator('details pre')).toBeHidden();
  await alert.locator('details summary').click();
  await expect(alert.locator('details pre')).toBeVisible();
  await expect(alert.locator('details pre')).toContainText('Receive: Io');
  await page.screenshot({ path: testInfo.outputPath('profile-failure.png') });

  // Opening detail dialog must show ONE unified alert (never two duplicate alerts)
  await card.getByRole('button', { name: '更多配置操作' }).click();
  const detailDialog = page.getByRole('dialog');
  await expect(detailDialog.getByRole('alert')).toHaveCount(1);
  await expect(detailDialog.getByRole('alert')).toContainText('未能应用配置');
  await page.keyboard.press('Escape');

  await page.getByText('本地',{exact:true}).click();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await page.getByText('全部',{exact:true}).click();
  await expect(card.getByRole('alert')).toBeVisible();
  await page.getByRole('textbox', {name:'搜索配置'}).fill('不存在的名称');
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('subscription sync with local restore and kernel rollback failure never claims runtime rolled back', async ({page}) => {
  await page.goto('/?panel=profiles&profile-count=2&mode=sync-rollback-failed');
  const card = page.getByRole('article').filter({ hasText: '日常网络配置' });
  await card.getByRole('button', { name: '更新订阅', exact: true }).click();
  await expect(card).toContainText('回滚失败 · 需恢复');
  await expect(card).not.toContainText('应用失败 · 已回滚');
  const alert = card.getByRole('alert');
  await expect(alert.locator('.notice-body')).toContainText('本地配置已恢复，但内核运行时回滚失败');
  await expect(alert.locator('.notice-body')).toContainText('不建议重复提交');
  await expect(alert.getByRole('button', { name: '核对运行状态' })).toBeVisible();
  await expect(alert.getByRole('button', { name: '查看日志' })).toBeVisible();
});

test('ping-only access never claims the active profile is running', async ({ page }) => {
  await page.goto('/?panel=profiles&mode=profile-ping-only');
  const status = page.locator('.config-card.active .in-use');
  await expect(status).toHaveText('状态待确认');
  await expect(status).not.toHaveAttribute('title', /已在内核运行/);
});
