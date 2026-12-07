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
  [900, 650, 'light'],
  [900, 650, 'dark'],
  [1200, 800, 'light'],
] as const) {
  test(`desktop route rules workspace add/edit/save flow at ${width}x${height} (${theme})`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height });
    const workspace = await openDesktopRouteRules(page, theme);

    await expect(workspace).toHaveClass(/desk-card/);
    await expect(workspace.getByRole('list', { name: '路由规则列表' })).toBeVisible();
    await expect(workspace.getByRole('listitem')).toHaveCount(2);

    const addBtn = workspace.getByRole('button', { name: '添加规则', exact: true });
    await expect(addBtn).toBeVisible();
    expect((await addBtn.boundingBox())!.height).toBeCloseTo(30, 1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);

    // 1. Focused Add Rule dialog -> validates empty value -> inserts at top (#1) -> sticky Save bar appears.
    await addBtn.click();
    const addDialog = page.getByRole('dialog', { name: '添加路由规则' });
    await expect(addDialog).toBeVisible();
    await addDialog.getByRole('button', { name: '添加到列表', exact: true }).click();
    await expect(addDialog.getByRole('alert')).toContainText('请输入至少一个匹配值');
    await addDialog.getByLabel('新建规则匹配值').fill('openai.com');
    await addDialog.getByRole('button', { name: '添加到列表', exact: true }).click();
    await expect(addDialog).toHaveCount(0);

    await expect(workspace.getByRole('listitem')).toHaveCount(3);
    await expect(workspace.getByRole('listitem').first()).toContainText('openai.com');

    // Sticky bottom save bar is unmistakable and visible without scrolling.
    const footer = workspace.locator('.workspace-footer');
    const saveBtn = footer.getByRole('button', { name: '保存更改', exact: true });
    const discardBtn = footer.getByRole('button', { name: '放弃修改', exact: true });
    await expect(saveBtn).toBeVisible();
    await expect(discardBtn).toBeVisible();
    const footerBox = (await footer.boundingBox())!;
    expect(footerBox.y + footerBox.height).toBeLessThanOrEqual(height);

    await page.screenshot({
      path: testInfo.outputPath(`desktop-route-rules-dirty-${width}-${theme}.png`),
      animations: 'disabled',
    });

    // 2. Edit target/values in right detail pane & inspect native JSON.
    const valuesInput = workspace.getByRole('textbox', { name: '匹配值' });
    await expect(valuesInput).toHaveValue('openai.com');
    await valuesInput.fill('api.openai.com');
    await expect(workspace.getByRole('listitem').first()).toContainText('api.openai.com');

    await workspace.getByRole('radio', { name: '原生 JSON', exact: true }).click();
    await expect(workspace.getByLabel('规则 1 原生 JSON')).toHaveValue(/api\.openai\.com/);

    // 3. Save via bottom Save button -> preview confirmation dialog -> save local overlay.
    await saveBtn.click();
    const confirmDialog = page.getByRole('dialog', { name: '保存本次完整路由规则覆盖？' });
    await expect(confirmDialog).toBeVisible();
    await confirmDialog.getByRole('button', { name: '确认仅保存本地', exact: true }).click();
    await expect(confirmDialog).toHaveCount(0);
    await expect(footer.getByRole('button', { name: '前往工作区应用', exact: true })).toBeVisible();
  });
}

test('narrow window (<800px) collapses split pane cleanly and edits rules in a dialog', async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 760, height: 580 });
  const workspace = await openDesktopRouteRules(page, 'light');

  await expect(workspace.getByRole('list', { name: '路由规则列表' })).toBeVisible();
  await expect(workspace.getByRole('complementary', { name: '规则详情编辑' })).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(760);

  await page.screenshot({
    path: testInfo.outputPath('desktop-route-rules-narrow-760-light.png'),
    animations: 'disabled',
  });

  // Clicking a rule in narrow mode opens the focused edit dialog.
  await workspace.getByRole('listitem').nth(1).getByRole('button').first().click();
  const editDialog = page.getByRole('dialog', { name: '编辑规则 #2' });
  await expect(editDialog).toBeVisible();
  await editDialog.getByRole('textbox', { name: '匹配值' }).fill('10.0.0.0/8');
  await editDialog.getByRole('button', { name: '完成', exact: true }).click();
  await expect(editDialog).toHaveCount(0);

  await expect(workspace.getByRole('listitem').nth(1)).toContainText('10.0.0.0/8');
  await expect(workspace.getByRole('button', { name: '保存更改', exact: true })).toBeVisible();
});

test('desktop route rules read-only state hides editing controls and sticky save bar', async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const workspace = await openDesktopRouteRules(page, 'light');
  await control(page, (c) => {
    c.readOnly = true;
  });
  await workspace.getByRole('button', { name: '刷新规则来源', exact: true }).click();

  await expect(workspace.getByText('当前配置暂不支持在此编辑路由规则')).toBeVisible();
  await expect(workspace.getByText(/此来源由插件托管或含未授权规则依赖/)).toBeVisible();
  await expect(workspace.getByRole('button', { name: '添加规则' })).toHaveCount(0);
  await expect(workspace.getByRole('button', { name: '保存更改' })).toHaveCount(0);
  await expect(workspace.getByRole('button', { name: '前往工作区应用' })).toHaveCount(0);

  await page.screenshot({
    path: testInfo.outputPath('desktop-route-rules-readonly-900-light.png'),
    animations: 'disabled',
  });
});
