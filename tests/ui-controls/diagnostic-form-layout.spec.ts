import { expect, test, type Locator } from '@playwright/test';

async function assertSingleRowForm(form: Locator, expectedHeight: number, viewportWidth: number) {
  const bounds = await form.locator('input,button').evaluateAll((elements) =>
    elements.map((element) => {
      const { height, top, right } = element.getBoundingClientRect();
      return { height, top, right };
    }),
  );
  expect(bounds.length).toBeGreaterThan(1);
  expect(bounds.every((box) => Math.abs(box.height - expectedHeight) <= 0.5 && box.right <= viewportWidth)).toBe(true);
  expect(Math.max(...bounds.map((box) => box.top)) - Math.min(...bounds.map((box) => box.top))).toBeLessThanOrEqual(1);
}

for (const [width, height, theme] of [[1200, 800, 'light'], [900, 650, 'dark']] as const) {
  test(`desktop diagnostic forms at ${width}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=nodes&theme=${theme}`);
    const nodeField = page.getByPlaceholder('搜索节点');
    await expect(nodeField).toBeVisible();
    const nodeHeight = (await nodeField.boundingBox())!.height;
    expect(nodeHeight).toBeCloseTo(30, 1);

    await page.goto(`/?panel=diagnostics-shell&theme=${theme}`);

    // 1. 链路诊断 unified probe bar
    const probeForm = page.locator('.diag-panel .diag-form');
    await expect(probeForm).toHaveCount(1);
    await assertSingleRowForm(probeForm.first(), nodeHeight, width);
    await page.screenshot({ animations: 'disabled', path: testInfo.outputPath(`diagnostics-trace-${theme}.png`) });

    // 2. 缓存检查 -> DNS 缓存
    await page.getByRole('tab', { name: '缓存检查' }).click();
    const dnsCacheForm = page.locator('.diag-panel .diag-form');
    await expect(dnsCacheForm).toHaveCount(1);
    await assertSingleRowForm(dnsCacheForm.first(), nodeHeight, width);
    await page.screenshot({ animations: 'disabled', path: testInfo.outputPath(`diagnostics-cache-${theme}.png`) });

    await page.getByLabel('缓存域名').focus();
    await page.keyboard.press('Tab');
    await expect(page.getByLabel('缓存列表上限')).toBeFocused();
    await page.getByRole('button', { name: '读取缓存' }).click();
    await expect.poll(() => page.evaluate(() => Reflect.get(window, 'a19Fixture').requests[0]?.kind)).toBe('dns_cache');

    // 3. 缓存检查 -> Fake-IP 映射
    await page.getByRole('radio', { name: 'Fake-IP 映射' }).click();
    const fakeIpForm = page.locator('.diag-panel .diag-form');
    await expect(fakeIpForm).toHaveCount(1);
    await assertSingleRowForm(fakeIpForm.first(), nodeHeight, width);

    await page.getByLabel('Fake-IP 查询方向').focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('option').last()).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByLabel('Fake-IP 查询方向')).toBeFocused();
  });
}
