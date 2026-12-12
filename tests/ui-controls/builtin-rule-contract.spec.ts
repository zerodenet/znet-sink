import { expect, test } from '@playwright/test';
import catalog from '../fixtures/builtin-rule-sets.json' with { type: 'json' };

test('host builtin catalog renders, searches and opens details without a tag field', async ({ page }, testInfo) => {
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/?panel=profiles-shell&host-builtin-catalog&builtin-alias');
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '规则', exact: true }).click();
  const list = page.locator('.list-scroll');
  await expect(list).toContainText(catalog[0].name);
  await expect(list).toContainText(catalog[0].id);
  await page.getByPlaceholder('搜索名称、标签或来源').fill(catalog[0].id);
  await expect(list.locator('.rule-item-card')).toHaveCount(1);
  for (const view of ['卡片视图', '列表视图']) {
    await page.getByRole('radio', { name: view }).click();
    const item = list.locator('.rule-item-card').filter({ hasText: catalog[0].id });
    await item.locator('.row-main').click();
    await expect(page.getByRole('dialog')).toContainText(catalog[0].id);
    await expect(page.getByRole('dialog')).toContainText('路由规则 1 条 · DNS 分流 1 条');
    await page.keyboard.press('Escape');
  }
  await page.screenshot({ path: testInfo.outputPath('builtin-rule-catalog.png') });
  expect(errors).toEqual([]);
});

test('DNS rule options use host builtin IDs as reference tags', async ({ page }) => {
  await page.goto('/?panel=dns&host-builtin-catalog');
  await page.getByRole('button', { name: '新增 DNS 分流', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'DNS 分流条件类型' }).click();
  await page.getByRole('option', { name: '规则集', exact: true }).click();
  await dialog.getByRole('button', { name: 'DNS 分流规则集' }).click();
  await page.getByRole('option', { name: `${catalog[0].name} · 内置 · ${catalog[0].id}`, exact: true }).click();
  await dialog.getByRole('button', { name: '添加分流', exact: true }).click();
  await page.getByRole('button', { name: '保存并应用', exact: true }).click();
  await expect(page.getByLabel('保存结果')).toContainText(catalog[0].id);
});
