import { expect, test } from '@playwright/test';

test('endpoint list scrolls between the fixed search and bottom navigation', async ({ page }, testInfo) => {
  await page.goto('/?panel=endpoints-shell&tab=endpoints&traffic-v1=1&theme=dark');
  const search = page.getByRole('textbox', { name: '搜索端点' });
  const navigation = page.getByRole('navigation', { name: '端点工作区' });
  const content = page.locator('.endpoint-content');
  await expect(search).toBeVisible();
  await expect(page.getByRole('article', { name: '端点 wg-a', exact: true })).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath('endpoints-dark.png'), animations: 'disabled' });

  await page.setViewportSize({ width: 640, height: 380 });
  const before = [await search.boundingBox(), await navigation.boundingBox()];
  expect(before[0]!.y).toBeLessThan((await content.boundingBox())!.y);
  expect(await content.evaluate(el => {
    el.scrollTop = el.scrollHeight;
    return el.scrollTop;
  })).toBeGreaterThan(0);
  expect(await search.boundingBox()).toEqual(before[0]);
  expect(await navigation.boundingBox()).toEqual(before[1]);

  await navigation.getByRole('radio', { name: '流量统计', exact: true }).click();
  await expect(page.getByRole('region', { name: '流量统计', exact: true })).toBeVisible();
  expect(await navigation.boundingBox()).toEqual(before[1]);
  await navigation.getByRole('radio', { name: '端点', exact: true }).click();
  await search.fill('wg-a');
  await expect(content.getByRole('article')).toHaveCount(1);
});

test('rule sections switch in place from the stable top toolbar', async ({ page }, testInfo) => {
  await page.goto('/?panel=profiles-shell&theme=dark');
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '规则', exact: true }).click();
  await page.getByRole('radio', { name: '卡片视图' }).click();
  const sections = page.getByRole('group', { name: '路由与规则集页面' });
  const ruleSet = sections.getByRole('button', { name: '规则集', exact: true });
  const routeRules = sections.getByRole('button', { name: '路由规则', exact: true });
  const cards = page.locator('.list-scroll');
  await expect(cards).toContainText('私有网络地址');
  await expect(ruleSet).toHaveAttribute('aria-pressed', 'true');
  expect((await sections.boundingBox())!.y + (await sections.boundingBox())!.height).toBeLessThanOrEqual((await cards.boundingBox())!.y);
  await page.screenshot({ path: testInfo.outputPath('rules-dark.png'), animations: 'disabled' });
  const before = await sections.boundingBox();
  await routeRules.click();
  await expect(page.getByRole('region', { name: '原生路由规则编辑器' })).toBeVisible();
  await expect(routeRules).toHaveAttribute('aria-pressed', 'true');
  expect(await sections.boundingBox()).toEqual(before);
  await expect(page.locator('.route-workspace').getByText('正在读取规则来源…')).toHaveCount(0);
  await ruleSet.click();
  await expect(cards).toBeVisible();
});

for (const [width, height, theme] of [[900, 650, 'dark'], [1200, 800, 'light']] as const) {
  test(`IPC controls share one row at ${width}px in ${theme}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=diagnostics-shell&theme=${theme}`);
    await page.getByRole('tab', { name: /IPC 监视器/ }).click();
    const toolbar = page.locator('.debug-toolbar');
    const metadata = toolbar.getByText(/120 帧 · TX 0 \/ RX 120/);
    await expect(metadata).toBeVisible();
    const counter = await metadata.boundingBox();
    expect(counter!.height).toBeLessThan(24);
    const actions = toolbar.getByRole('button');
    await expect(actions).toHaveCount(8);
    for (const button of await actions.all()) {
      const bounds = (await button.boundingBox())!;
      expect(bounds.y).toBeLessThanOrEqual(counter!.y);
      expect(bounds.y + bounds.height).toBeGreaterThanOrEqual(counter!.y + counter!.height);
      expect(bounds.x + bounds.width).toBeLessThanOrEqual(width);
    }
    await expect(page.getByRole('complementary', { name: 'IPC 帧检查器' })).toBeVisible();
    await page.screenshot({ path: testInfo.outputPath(`ipc-${theme}.png`), animations: 'disabled' });

    await toolbar.getByRole('button', { name: '暂停自动刷新' }).click();
    await toolbar.getByRole('button', { name: '详细采集', exact: true }).click();
    await expect(toolbar.getByRole('button', { name: '停止采集' })).toHaveAttribute('aria-pressed', 'true');
    await toolbar.getByRole('button', { name: '停止采集' }).click();
    await expect(toolbar.getByRole('button', { name: '继续自动刷新' })).toBeVisible();
    await toolbar.getByRole('button', { name: '展开全部 IPC 帧' }).click();
    await expect(page.locator('.debug-row.expanded').first()).toBeVisible();
    await toolbar.getByRole('button', { name: '折叠全部 IPC 帧' }).click();
    await expect(page.locator('.debug-row.expanded')).toHaveCount(0);
    await toolbar.getByRole('button', { name: '仅看错误帧' }).click();
    await expect(toolbar.getByRole('button', { name: '仅看错误帧' })).toHaveAttribute('aria-pressed', 'true');
    await toolbar.getByRole('button', { name: '仅看错误帧' }).click();
    await toolbar.getByRole('button', { name: '清空 IPC 帧' }).click();
    await expect(toolbar.getByRole('button', { name: '确认清空' })).toBeVisible();
  });
}

test('desktop redacted export action still opens the redacted preview', async ({ page }, testInfo) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {
      invoke: async (command: string, { request }: { request?: { items: unknown[] } } = {}) => {
        if (command !== 'log_export_preview' || !request) return;
        return { planId: 'fixture-log-preview', count: request.items.length, bytes: 150,
          classifiedCount: 1, unclassifiedCount: request.items.length - 1, partial: false };
      },
    } });
  });
  await page.goto('/?panel=profiles-shell&log-design&theme=dark&native-documents=desktop');
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '日志', exact: true }).click();
  const action = page.getByRole('button', { name: '脱敏导出' });
  await expect(action).toBeEnabled();
  await expect(action).toHaveText('');
  await page.screenshot({ path: testInfo.outputPath('logs-dark.png'), animations: 'disabled' });
  await action.click();
  const dialog = page.getByRole('dialog', { name: '固定脱敏日志范围' });
  await expect(dialog.getByRole('article', { name: '固定脱敏日志预览' })).toContainText('12 条日志');
});
