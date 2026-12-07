import { expect, test, type Page } from '@playwright/test';

const control = (page: Page, fn: (c: any) => unknown) =>
  page.evaluate((source) => eval(`(${source})`)((window as any).routeEditorFixture), fn.toString());

async function openDesktopRouteRules(page: Page, theme: 'light' | 'dark') {
  await page.goto(`/?panel=profiles-shell&theme=${theme}`);
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '规则', exact: true }).click();
  const sections = page.getByRole('group', { name: '路由与规则集页面' });
  await sections.getByRole('button', { name: '路由规则', exact: true }).click();
  const workspace = page.getByRole('region', { name: '原生路由规则编辑器' });
  await expect(workspace).toBeVisible();
  await expect(workspace.getByText('正在读取规则来源…')).toHaveCount(0);
  return workspace;
}

for (const [width, height, theme] of [
  [1200, 800, 'light'],
  [900, 650, 'dark'],
] as const) {
  test(`desktop route rules workspace follows shared card surface and compact sizing at ${width}px (${theme})`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height });
    const workspace = await openDesktopRouteRules(page, theme);

    await expect(workspace).toHaveClass(/desk-card/);
    await expect(workspace.getByRole('list', { name: '路由规则列表' })).toBeVisible();
    await expect(workspace.getByRole('listitem')).toHaveCount(2);

    const addBtn = workspace.getByRole('button', { name: '添加路由规则', exact: true });
    const previewBtn = workspace.getByRole('button', { name: '预览全部规则', exact: true });
    await expect(addBtn).toBeVisible();
    await expect(previewBtn).toBeVisible();
    expect((await addBtn.boundingBox())!.height).toBeCloseTo(30, 1);
    expect((await previewBtn.boundingBox())!.height).toBeCloseTo(30, 1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);

    // Select rule 2 (simple IP rule) -> visual form is active; verify visual edit updates list summary.
    await workspace.getByRole('listitem').nth(1).getByRole('button').first().click();
    const valuesInput = workspace.getByRole('textbox', { name: '匹配值' });
    await expect(valuesInput).toHaveValue('192.0.2.0/24');
    await valuesInput.fill('10.0.0.0/8');
    await expect(workspace.getByRole('listitem').nth(1)).toContainText('10.0.0.0/8');
    await page.screenshot({
      path: testInfo.outputPath(`desktop-route-rules-visual-${width}-${theme}.png`),
      animations: 'disabled',
    });

    // Switch to native JSON view and verify exact text is accessible.
    await workspace.getByRole('radio', { name: '原生 JSON', exact: true }).click();
    await expect(workspace.getByLabel('规则 2 原生 JSON')).toHaveValue(/10\.0\.0\.0\/8/);

    await page.screenshot({
      path: testInfo.outputPath(`desktop-route-rules-json-${width}-${theme}.png`),
      animations: 'disabled',
    });
  });
}

test('desktop route rules read-only state hides disabled editing controls and bogus pending-apply banner', async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  const workspace = await openDesktopRouteRules(page, 'light');
  await control(page, (c) => {
    c.readOnly = true;
  });
  await workspace.getByRole('button', { name: '刷新规则来源', exact: true }).click();

  await expect(workspace.getByText('当前配置暂不支持在此编辑路由规则')).toBeVisible();
  await expect(workspace.getByText(/此来源由插件托管或含未授权规则依赖/)).toBeVisible();
  await expect(workspace.getByRole('button', { name: '添加路由规则' })).toHaveCount(0);
  await expect(workspace.getByRole('button', { name: '预览全部规则' })).toHaveCount(0);
  await expect(workspace.getByRole('button', { name: '前往工作区预检/应用' })).toHaveCount(0);

  await page.screenshot({
    path: testInfo.outputPath('desktop-route-rules-readonly-light.png'),
    animations: 'disabled',
  });
});
