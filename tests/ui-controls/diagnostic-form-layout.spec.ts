import { expect, test } from '@playwright/test';

for (const [width, height, theme] of [[1200, 800, 'light'], [900, 650, 'dark']] as const) {
  test(`desktop diagnostic forms at ${width}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=nodes&theme=${theme}`);
    const nodeField = page.getByPlaceholder('搜索节点');
    await expect(nodeField).toBeVisible();
    const nodeHeight = (await nodeField.boundingBox())!.height;
    expect(nodeHeight).toBe(30);
    await page.goto(`/?panel=diagnostics-shell&theme=${theme}`);
    const forms = page.locator('.diag-panel .diag-form');
    await expect(forms).toHaveCount(4);
    for (const form of await forms.all()) {
      const bounds = await form.locator('input,button').evaluateAll(elements =>
        elements.map(element => {
          const { height, top, right } = element.getBoundingClientRect();
          return { height, top, right };
        }));
      expect(bounds.length).toBeGreaterThan(1);
      expect(bounds.every(box => box.height === nodeHeight && box.right <= width)).toBe(true);
      expect(Math.max(...bounds.map(box => box.top)) - Math.min(...bounds.map(box => box.top))).toBe(0);
    }
    await page.screenshot({animations: 'disabled', path: testInfo.outputPath(`diagnostics-${theme}.png`)});
    await page.getByLabel('缓存域名').focus();
    await page.keyboard.press('Tab');
    await expect(page.getByLabel('缓存列表上限')).toBeFocused();
    await page.getByLabel('Fake-IP 查询方向').focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('option').last()).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByLabel('Fake-IP 查询方向')).toBeFocused();
    await page.getByRole('button', {name:'读取缓存'}).click();
    await expect.poll(() => page.evaluate(() => Reflect.get(window, 'a19Fixture').requests[0]?.kind)).toBe('dns_cache');
  });
}
