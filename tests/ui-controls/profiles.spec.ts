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
