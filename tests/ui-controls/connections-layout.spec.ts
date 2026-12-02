import { expect, test } from '@playwright/test';

for (const [width, height, theme] of [[1200, 800, 'light'], [900, 650, 'dark']] as const) {
  test(`desktop connection sample at ${width}px in ${theme}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=connections-shell&theme=${theme}`);
    const table = page.getByRole('table', { name: '实时连接' });
    await expect(table.getByRole('row')).toHaveCount(17);
    const row = table.getByRole('row').filter({ hasText: 'resolver.example.test' });
    await expect(row.getByRole('cell').nth(3)).toHaveText('—42 KB');
    await expect(row.getByRole('cell').nth(4)).toContainText('/s');
    await expect(row).toContainText('Updater');
    await expect(row).toContainText('Media · default');
    await expect(row).toContainText('#6');
    await expect(row).toContainText('35s');
    await expect(table).toContainText('forwarded');
    const bounds = await row.boundingBox();
    expect(bounds!.height).toBeGreaterThanOrEqual(36);
    expect(bounds!.height).toBeLessThanOrEqual(40);
    expect(await table.evaluate(el => el.getBoundingClientRect().right)).toBeLessThanOrEqual(width);
    await page.screenshot({path: testInfo.outputPath(`connections-${width}-${theme}.png`), animations: 'disabled'});
    const details = row.getByRole('button', {name: '查看连接 resolver.example.test:443'});
    await details.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog')).toContainText('累计上传');
    await expect(page.getByRole('dialog')).toContainText('实时速率');
  });
}

test('live controls retain the search, pause and close-review paths', async ({page}) => {
  await page.goto('/?panel=connections-shell');
  const search = page.getByRole('searchbox', {name:'搜索连接'});
  await search.fill('Updater');
  const table = page.getByRole('table', {name:'实时连接'});
  await expect(table.getByRole('row')).toHaveCount(5);
  await page.getByRole('button',{name:'暂停查看'}).click();
  await expect(page.getByText('列表显示已暂停，后台实时连接状态仍在更新。')).toBeVisible();
  await table.getByRole('button',{name:'核对终止连接 resolver.example.test:443'}).click();
  await expect(page.getByText('选择连接关闭',{exact:true})).toBeVisible();
  await expect(page.getByText('原活动行或暂停内容可能过期', {exact:false})).toBeVisible();
});
