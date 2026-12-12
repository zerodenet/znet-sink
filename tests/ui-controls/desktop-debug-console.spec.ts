import { expect, test } from '@playwright/test';

for (const [width, height, theme] of [[1200, 800, 'light'], [900, 650, 'dark']] as const) {
  test(`developer debug console renders all five modules cleanly at ${width}px (${theme})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=diagnostics-shell&theme=${theme}`);

    const consoleRoot = page.locator('.debug-console');
    await expect(consoleRoot).toBeVisible();
    await expect(page.getByLabel('当前运行时上下文')).toBeVisible();

    const assertNoHorizontalOverflow = async () => {
      const overflow = await consoleRoot.evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(overflow).toBeLessThanOrEqual(1);
    };

    // 1. 链路诊断
    await expect(page.getByRole('region', { name: '链路诊断' })).toBeVisible();
    await expect(page.getByLabel('诊断目标')).toBeVisible();
    await assertNoHorizontalOverflow();
    await page.screenshot({
      animations: 'disabled',
      path: testInfo.outputPath(`debug-console-trace-${width}-${theme}.png`),
    });

    // 2. 缓存检查 (DNS 缓存 + Fake-IP 映射)
    await page.getByRole('tab', { name: '缓存检查' }).click();
    await expect(page.getByRole('region', { name: '缓存检查' })).toBeVisible();
    await expect(page.getByLabel('缓存域名')).toBeVisible();
    await assertNoHorizontalOverflow();
    await page.screenshot({
      animations: 'disabled',
      path: testInfo.outputPath(`debug-console-cache-${width}-${theme}.png`),
    });

    await page.getByRole('radio', { name: 'Fake-IP 映射' }).click();
    await expect(page.getByLabel('Fake-IP 查询方向')).toBeVisible();
    await assertNoHorizontalOverflow();

    // 3. IPC 监视器 (Master-Detail + 关键字筛选)
    await page.getByRole('tab', { name: /IPC 监视器/ }).click();
    await expect(page.getByRole('region', { name: 'IPC 监视器' })).toBeVisible();
    const inspector = page.getByRole('complementary', { name: 'IPC 帧检查器' });
    await expect(inspector).toBeVisible();
    await expect(page.locator('.debug-row.selected')).toHaveCount(1);
    await assertNoHorizontalOverflow();
    await page.screenshot({
      animations: 'disabled',
      path: testInfo.outputPath(`debug-console-ipc-${width}-${theme}.png`),
    });

    await page.getByLabel('筛选 IPC 帧关键字').fill('#120');
    await expect(page.locator('.debug-row')).toHaveCount(1);
    await expect(inspector).toContainText('#120');
    await page.getByLabel('筛选 IPC 帧关键字').fill('');

    // 4. 模块状态
    await page.getByRole('tab', { name: '模块状态' }).click();
    await expect(page.getByRole('region', { name: '模块状态' })).toBeVisible();
    await expect(page.getByLabel('模块状态汇总')).toBeVisible();
    await assertNoHorizontalOverflow();
    await page.screenshot({
      animations: 'disabled',
      path: testInfo.outputPath(`debug-console-modules-${width}-${theme}.png`),
    });

    // 5. 版本管理
    await page.getByRole('tab', { name: '版本管理' }).click();
    await expect(page.getByRole('heading', { name: '版本管理' })).toBeVisible();
    await expect(page.getByRole('tablist', { name: '应用发布渠道' })).toBeVisible();
    await expect(page.getByLabel('检索应用版本')).toBeVisible();
    await assertNoHorizontalOverflow();
    await page.screenshot({
      animations: 'disabled',
      path: testInfo.outputPath(`debug-console-versions-${width}-${theme}.png`),
    });
  });
}
