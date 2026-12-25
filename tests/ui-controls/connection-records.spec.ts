import { expect, test } from '@playwright/test';

test('history explains retention and exports the filter independently of loaded pages', async ({page}, testInfo) => {
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.addInitScript(() => {
    (window as any).__TAURI_INTERNALS__ = {
      invoke: async (command: string, args: unknown) => {
        if (command !== 'gui_connection_history_export') throw new Error(`unexpected command: ${command}`);
        (window as any).__historyExport = args;
        return { path: '/fixture/connection-records.json', records: 120 };
      },
    };
  });
  await page.goto('/?panel=connections-shell&theme=dark');
  await page.getByRole('tab', {name: '连接记录', exact: true}).click();
  await expect(page.getByRole('button', {name: '查看连接 records.test:443'}).first()).toBeVisible();
  const table = page.getByRole('table', {name: '连接记录'});
  await expect(table.getByRole('row')).toHaveCount(51);
  const firstHeader = await table.getByRole('columnheader', {name: '目标地址'}).boundingBox();
  const scroll = page.locator('.connection-scroll');
  await scroll.evaluate(el => { el.scrollTop = el.scrollHeight; });
  await expect(table.getByRole('row')).toHaveCount(101);
  expect((await table.getByRole('columnheader', {name: '目标地址'}).boundingBox())?.y).toBe(firstHeader?.y);
  const info = page.locator('.connection-toolbar').getByRole('button', {name: '记录范围与保留限制', exact: true});
  await expect(page.getByLabel('记录开始时间')).toHaveCount(0);
  await info.click();
  await expect(page.getByRole('note')).toContainText('缺失数量未知');
  await expect(page.getByRole('note')).toContainText('10,000');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('note')).toHaveCount(0);
  await expect(info).toBeFocused();
  await page.getByRole('searchbox', {name: '搜索连接'}).fill('records.test');
  await page.getByRole('button', {name: '筛选', exact: true}).click();
  await expect(page.getByLabel('记录开始时间')).toHaveCSS('height', '30px');
  await expect(page.getByLabel('记录结束时间')).toHaveCSS('height', '30px');
  await page.getByLabel('记录开始时间').fill('2026-09-11T08:00');
  await page.keyboard.press('Escape');
  await expect(page.getByLabel('记录开始时间')).toHaveCount(0);
  await page.screenshot({path: testInfo.outputPath('connection-records-desktop.png'), animations:'disabled'});
  await page.waitForTimeout(350);
  await page.getByRole('button', {name: '导出筛选记录', exact: true}).click();
  await page.getByRole('button', {name: '更多操作', exact: true}).click();
  await expect(page.getByRole('menuitem', {name: '打开导出位置'})).toBeVisible();
  await page.keyboard.press('Escape');
  const request = await page.evaluate(() => (window as any).__historyExport.query);
  expect(request.search).toBe('records.test');
  expect(request.capturedAfterMs).toBeGreaterThan(0);
  expect(request.beforeId).toBeUndefined();
  expect(request.limit).toBeUndefined();
  expect(errors).toEqual([]);
  await page.setViewportSize({width: 390, height: 650});
  await expect(page.getByRole('button', {name: '导出筛选记录', exact: true})).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.getByRole('button', {name: '查看连接 records.test:443'}).first().scrollIntoViewIfNeeded();
  await page.getByRole('button', {name: '查看连接 records.test:443'}).first().click();
  const details = page.getByRole('dialog');
  await expect(details).toBeVisible();
  await expect(details.getByText('198.18.0.2', { exact: true })).toBeVisible();
  await expect(details.getByText('fake_ip', { exact: true })).toBeVisible();
  await expect(details.getByText('hit', { exact: true })).toBeVisible();
  await page.screenshot({path: testInfo.outputPath('connection-records-narrow.png'), fullPage: true});
});
