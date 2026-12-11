import { expect, test } from '@playwright/test';

test('empty live connections retain the bordered workspace and table headers', async ({page}, testInfo) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await page.goto('/?panel=connections-shell&theme=dark&empty');
  const workspace = page.locator('.connections-shell');
  await expect(workspace).toHaveCSS('border-top-width', '1px');
  await expect(workspace.getByRole('table', {name:'实时连接'}).getByRole('columnheader', {name:'目标地址'})).toBeVisible();
  await expect(workspace.getByText('暂无活动连接', {exact:true})).toBeVisible();
  await expect(workspace.locator('footer')).toContainText('显示 0 条');
  const bounds = (await workspace.boundingBox())!;
  const footer = (await workspace.locator('footer').boundingBox())!;
  expect(bounds.y + bounds.height - footer.y - footer.height).toBeLessThan(2);
  await page.screenshot({path:testInfo.outputPath('connections-live-empty.png'),animations:'disabled'});
});

for (const [width, height, theme] of [[1200, 800, 'light'], [900, 650, 'dark']] as const) {
  test(`desktop connection sample at ${width}px in ${theme}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=connections-shell&theme=${theme}`);
    const table = page.getByRole('table', { name: '实时连接' });
    await expect(table.getByRole('row')).toHaveCount(17);
    const row = table.getByRole('row').filter({ hasText: 'resolver.example.test' });
    const up = row.getByRole('cell').nth(3);
    const zero = table.getByRole('row').filter({hasText:'media.example.test'}).getByRole('cell').nth(3);
    await expect(up).toHaveText('—');
    await expect(zero).toHaveText('0 B/s');
    await expect(row).not.toContainText('Updater');
    await expect(row).not.toContainText('Media');
    await expect(row.getByRole('cell').nth(4)).toHaveText('62 KB/s');
    if(width === 1200) await page.screenshot({path:testInfo.outputPath('single-rate.png'),animations:'disabled'});
    await page.getByText('累计',{exact:true}).click();
    await expect(up).toHaveText('42 KB');
    await expect(zero).toHaveText('0 B');
    await expect(row.getByRole('cell').nth(4)).toHaveText('660 KB');
    if(width === 1200) await page.screenshot({path:testInfo.outputPath('single-total.png'),animations:'disabled'});
    await page.getByText('速率',{exact:true}).click();
    await expect(up).toHaveText('—');
    expect(await table.evaluate(el => el.getBoundingClientRect().right)).toBeLessThanOrEqual(width);
    await page.screenshot({path: testInfo.outputPath(`connections-${width}-${theme}.png`), animations: 'disabled'});
    const details = row.getByRole('button', {name: '查看连接 resolver.example.test:443'});
    await details.focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Updater');
    await expect(dialog).toContainText('命中规则');
    await expect(dialog).toContainText('Media');
    await expect(dialog).toContainText('开始时间');
    if(width === 900) await page.screenshot({path:testInfo.outputPath('single-detail.png'),animations:'disabled'});
    await expect(dialog).toContainText('#6');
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
  await page.getByRole('button',{name:'筛选',exact:true}).click();
  await page.getByLabel('按协议过滤').click();
  await page.getByRole('option',{name:'UDP',exact:true}).click();
  await expect(table.getByRole('row')).toHaveCount(2);
  await page.getByRole('button',{name:'暂停查看'}).click();
  await expect(page.getByText('列表显示已暂停，后台实时连接状态仍在更新。')).toBeVisible();
  await table.getByRole('button',{name:'核对终止连接 resolver.example.test:443'}).click();
  await expect(page.getByText('选择连接关闭',{exact:true})).toBeVisible();
  await expect(page.getByText('原活动行或暂停内容可能过期', {exact:false})).toBeVisible();
});
