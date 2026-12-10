import { expect, test, type Page } from '@playwright/test';

const control = (page: Page, fn: (c: any) => unknown) =>
  page.evaluate((source) => eval(`(${source})`)((window as any).routeEditorFixture), fn.toString());

async function openRulesTab(page: Page, theme: 'light' | 'dark', extraQuery = '') {
  await page.goto(`/?panel=profiles-shell&theme=${theme}${extraQuery}`);
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '规则', exact: true }).click();
  await expect(page.getByRole('group', { name: '路由与规则集页面' })).toBeVisible();
}

async function assertMutuallyExclusivePane(page: Page, activePane: 'rule-sets' | 'routes') {
  const hiddenPane = activePane === 'routes' ? 'rule-sets' : 'routes';
  const metrics = await page.evaluate(
    ({ activeName, hiddenName }) => {
      const activeEl = document.querySelector(`[data-rules-pane="${activeName}"]`) as HTMLElement | null;
      const hiddenEl = document.querySelector(`[data-rules-pane="${hiddenName}"]`) as HTMLElement | null;
      const activeStyle = activeEl ? getComputedStyle(activeEl) : null;
      const hiddenStyle = hiddenEl ? getComputedStyle(hiddenEl) : null;
      const hiddenFocusable = hiddenEl
        ? Array.from(
            hiddenEl.querySelectorAll('button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'),
          ).filter((node) => {
            const el = node as HTMLElement;
            return el.offsetWidth > 0 || el.offsetHeight > 0 || el.getClientRects().length > 0;
          }).length
        : 0;
      const toolbarEl = document.querySelector('.rules-top-toolbar') as HTMLElement | null;
      return {
        activeDisplay: activeStyle?.display ?? null,
        activeHeight: activeEl?.getBoundingClientRect().height ?? 0,
        activeTop: activeEl?.getBoundingClientRect().top ?? 0,
        activeHiddenAttr: activeEl?.hidden ?? null,
        hiddenExists: Boolean(hiddenEl),
        hiddenDisplay: hiddenStyle?.display ?? null,
        hiddenHeight: hiddenEl?.getBoundingClientRect().height ?? 0,
        hiddenAttr: hiddenEl?.hidden ?? null,
        hiddenInert: hiddenEl?.inert ?? null,
        hiddenFocusable,
        toolbarTop: toolbarEl?.getBoundingClientRect().top ?? 0,
      };
    },
    { activeName: activePane, hiddenName: hiddenPane },
  );

  expect(metrics.activeDisplay).toBe('flex');
  expect(metrics.activeHeight).toBeGreaterThan(360);
  expect(metrics.activeHiddenAttr).toBe(false);
  expect(metrics.toolbarTop).toBeLessThan(metrics.activeTop);

  if (metrics.hiddenExists) {
    expect(metrics.hiddenDisplay).toBe('none');
    expect(metrics.hiddenHeight).toBe(0);
    expect(metrics.hiddenAttr).toBe(true);
    expect(metrics.hiddenInert).toBe(true);
    expect(metrics.hiddenFocusable).toBe(0);
  }
}

async function openDesktopRouteRules(page: Page, theme: 'light' | 'dark', extraQuery = '') {
  await openRulesTab(page, theme, extraQuery);
  await assertMutuallyExclusivePane(page, 'rule-sets');
  const sections = page.getByRole('group', { name: '路由与规则集页面' });
  await sections.getByRole('button', { name: '路由规则', exact: true }).click();
  const workspace = page.getByRole('region', { name: '原生路由规则编辑器' });
  await expect(workspace).toBeVisible();
  await expect(workspace.getByText('正在读取路由规则…')).toHaveCount(0);
  await assertMutuallyExclusivePane(page, 'routes');
  return workspace;
}

for (const [width, height, theme] of [
  [625, 650, 'light'],
  [900, 650, 'light'],
  [900, 650, 'dark'],
  [1200, 800, 'light'],
] as const) {
  test(`C1 mutually exclusive panes, scroll preservation & draft guard at ${width}x${height} (${theme})`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height });
    await openRulesTab(page, theme, '&many-rules');
    const sections = page.getByRole('group', { name: '路由与规则集页面' });
    const ruleSetsBtn = sections.getByRole('button', { name: '规则集', exact: true });
    const routesBtn = sections.getByRole('button', { name: '路由规则', exact: true });

    await assertMutuallyExclusivePane(page, 'rule-sets');

    // Scroll down in rule sets list, switch to routes and back, verify scroll position preserved
    const scrolled = await page.evaluate(() => {
      const list = document.querySelector('[data-rules-pane="rule-sets"] .list-scroll') as HTMLElement | null;
      if (!list) return 0;
      list.scrollTop = 260;
      return list.scrollTop;
    });
    expect(scrolled).toBeGreaterThan(100);

    // Repeated switching back and forth must always keep strict mutual exclusion
    for (let i = 0; i < 2; i++) {
      await routesBtn.click();
      await assertMutuallyExclusivePane(page, 'routes');
      await ruleSetsBtn.click();
      await assertMutuallyExclusivePane(page, 'rule-sets');
    }

    const restoredScroll = await page.evaluate(() => {
      const list = document.querySelector('[data-rules-pane="rule-sets"] .list-scroll') as HTMLElement | null;
      return list?.scrollTop ?? 0;
    });
    expect(restoredScroll).toBe(scrolled);

    // Make unsaved draft in route rules, attempt to switch to rule sets -> cancel keeps draft, confirm discards
    await routesBtn.click();
    const workspace = page.getByRole('region', { name: '原生路由规则编辑器' });
    await expect(workspace.getByRole('listitem')).toHaveCount(2);
    await workspace.getByRole('button', { name: '添加规则', exact: true }).click();
    const addDialog = page.getByRole('dialog', { name: '添加路由规则' });
    await addDialog.getByLabel('新建规则匹配值').fill('draft-guard.test');
    await addDialog.getByRole('button', { name: '添加到列表', exact: true }).click();
    await expect(workspace.getByRole('listitem')).toHaveCount(3);

    await ruleSetsBtn.click();
    const leaveDialog = page.getByRole('dialog', { name: '放弃未保存的路由规则？' });
    await expect(leaveDialog).toBeVisible();
    await leaveDialog.getByRole('button', { name: '继续编辑', exact: true }).click();
    await expect(leaveDialog).toHaveCount(0);
    await assertMutuallyExclusivePane(page, 'routes');
    await expect(workspace.getByRole('listitem')).toHaveCount(3);

    await ruleSetsBtn.click();
    await expect(leaveDialog).toBeVisible();
    await leaveDialog.getByRole('button', { name: '放弃修改并离开', exact: true }).click();
    await expect(leaveDialog).toHaveCount(0);
    await assertMutuallyExclusivePane(page, 'rule-sets');
  });
}

for (const [width, height, theme] of [
  [900, 650, 'light'],
  [900, 650, 'dark'],
  [1200, 800, 'light'],
  [1200, 800, 'dark'],
] as const) {
  test(`desktop route rules workspace add/edit/reorder/save flow at ${width}x${height} (${theme})`, async ({
    page,
  }, testInfo) => {
    await page.setViewportSize({ width, height });
    const workspace = await openDesktopRouteRules(page, theme);

    await expect(workspace).toHaveClass(/desk-card/);
    await expect(workspace.getByRole('list', { name: '路由规则列表' })).toBeVisible();
    await expect(workspace.getByRole('listitem')).toHaveCount(2);
    await expect(workspace.getByRole('complementary', { name: '规则详情编辑' })).toBeVisible();

    const addBtn = workspace.getByRole('button', { name: '添加规则', exact: true });
    await expect(addBtn).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);

    // 1. Add Rule dialog -> validates empty value -> inserts at top (#1) -> sticky Save bar appears.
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

    // Sticky bottom save bar is visible without scrolling.
    const footer = workspace.locator('.workspace-footer');
    const saveBtn = footer.getByRole('button', { name: '保存并应用', exact: true });
    const discardBtn = footer.getByRole('button', { name: '放弃修改', exact: true });
    await expect(saveBtn).toBeVisible();
    await expect(discardBtn).toBeVisible();
    const footerBox = (await footer.boundingBox())!;
    expect(footerBox.y + footerBox.height).toBeLessThanOrEqual(height);

    // 2. Reorder down & back up in detail pane
    await workspace.getByRole('button', { name: '下移规则 1', exact: true }).click();
    await expect(workspace.getByRole('listitem').nth(1)).toContainText('openai.com');
    await workspace.getByRole('button', { name: '上移规则 2', exact: true }).click();
    await expect(workspace.getByRole('listitem').first()).toContainText('openai.com');

    await page.screenshot({
      path: testInfo.outputPath(`desktop-route-rules-dirty-${width}-${theme}.png`),
      animations: 'disabled',
    });

    // 3. Edit values in right detail pane & inspect native JSON.
    const valuesInput = workspace.getByRole('textbox', { name: '匹配值' });
    await expect(valuesInput).toHaveValue('openai.com');
    await valuesInput.fill('api.openai.com');
    await expect(workspace.getByRole('listitem').first()).toContainText('api.openai.com');

    await workspace.getByRole('radio', { name: '原生 JSON', exact: true }).click();
    await expect(workspace.getByLabel('规则 1 原生 JSON')).toHaveValue(/api\.openai\.com/);

    // 4. Direct save into ProxyConfig
    await saveBtn.click();
    await expect(footer).toContainText('已直接保存');
    await expect(workspace.getByText('活动代理配置已变化，刷新可载入最新路由规则。')).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath(`route-save-success-${width}-${theme}.png`), animations: 'disabled' });

    // An external update with no draft reloads automatically; a dirty draft stays protected.
    const reads = await control(page, c => c.calls.filter((call: any) => call.kind === 'snapshot').length);
    await control(page, c => c.externalChange());
    await expect.poll(() => control(page, c => c.calls.filter((call: any) => call.kind === 'snapshot').length)).toBeGreaterThan(reads as number);
    await expect(workspace.getByText('活动代理配置已变化，刷新可载入最新路由规则。')).toHaveCount(0);
    await workspace.getByLabel('规则 1 原生 JSON').fill('{"condition":{"type":"domain","values":["draft.test"]},"action":{"type":"direct"}}');
    await control(page, c => c.externalChange());
    await expect(workspace.getByText('活动代理配置已变化，刷新可载入最新路由规则。')).toBeVisible();
    await expect(saveBtn).toHaveCount(0);
    await expect(footer.getByRole('button', { name: '重新载入规则' })).toBeEnabled();
  });
}

test('narrow window (625px) collapses split pane cleanly and edits rules in a dialog', async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 625, height: 650 });
  const workspace = await openDesktopRouteRules(page, 'light');

  await expect(workspace.getByRole('list', { name: '路由规则列表' })).toBeVisible();
  await expect(workspace.getByRole('complementary', { name: '规则详情编辑' })).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(625);

  await page.screenshot({
    path: testInfo.outputPath('desktop-route-rules-narrow-625-light.png'),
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
  await expect(workspace.getByRole('button', { name: '保存并应用', exact: true })).toBeVisible();
});

test('desktop route rules read-only state hides editing controls and sticky save bar', async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const workspace = await openDesktopRouteRules(page, 'light');
  await control(page, (c) => {
    c.readOnly = true;
  });
  await workspace.getByRole('button', { name: '刷新路由规则', exact: true }).click();

  await expect(workspace.getByText('当前配置暂不支持在此编辑路由规则')).toBeVisible();
  await expect(workspace.getByText(/此来源由插件托管或含未授权规则依赖/)).toBeVisible();
  await expect(workspace.getByRole('button', { name: '添加规则' })).toHaveCount(0);
  await expect(workspace.getByRole('button', { name: '保存并应用' })).toHaveCount(0);

  await page.screenshot({
    path: testInfo.outputPath('desktop-route-rules-readonly-900-light.png'),
    animations: 'disabled',
  });
});

test('C2 route editor selects local Starters endpoint, excludes inbound-only endpoint, and persists across reopen', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  const workspace = await openDesktopRouteRules(page, 'light');

  // Add a rule targeting local endpoint Starters
  await workspace.getByRole('button', { name: '添加规则', exact: true }).click();
  const addDialog = page.getByRole('dialog', { name: '添加路由规则' });
  await addDialog.getByLabel('新建规则匹配值').fill('office.internal.test');
  await addDialog.getByRole('button', { name: '新建规则路由目标' }).click();
  await expect(page.getByRole('option', { name: '端点 · Starters（本地）', exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: /Listen-only/ })).toHaveCount(0);
  await expect(page.getByRole('option', { name: /Cfg-disabled/ })).toHaveCount(0);
  await page.getByRole('option', { name: '端点 · Starters（本地）', exact: true }).click();
  await addDialog.getByRole('button', { name: '添加到列表', exact: true }).click();

  await expect(workspace.getByRole('listitem').first()).toContainText('office.internal.test');
  await expect(workspace.getByRole('listitem').first()).toContainText('Starters');

  // Save directly and re-verify persisted target after refresh
  await workspace.locator('.workspace-footer').getByRole('button', { name: '保存并应用', exact: true }).click();
  await expect(workspace.locator('.workspace-footer')).toContainText('已直接保存');

  await workspace.getByRole('button', { name: '刷新路由规则', exact: true }).click();
  await expect(workspace.getByRole('listitem').first()).toContainText('office.internal.test');
  await expect(workspace.getByRole('listitem').first()).toContainText('Starters');
});

test('C6 rule-set workspace restores card/list views, search/source/status filters, reference counts, and read-only details', async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  await openRulesTab(page, 'dark', '&rich-rules');

  const pane = page.locator('[data-rules-pane="rule-sets"]');
  await expect(pane).toContainText('当前配置「dog-sub」：4 个规则集');

  // Verify real route & DNS reference counts derived from activeConfig.content
  const aiItem = pane.locator('.rule-item-card', { hasText: 'AI 服务域名' });
  await expect(aiItem).toContainText('路由引用 2');
  await expect(aiItem).toContainText('DNS 引用 1');

  // Toggle between 卡片视图 and 列表视图
  await pane.getByRole('radio', { name: '列表视图', exact: true }).click();
  await expect(pane.locator('.items-list').first()).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath('c6-rules-list-1200-dark.png'), animations: 'disabled' });
  await pane.getByRole('radio', { name: '卡片视图', exact: true }).click();
  await expect(pane.locator('.items-grid').first()).toBeVisible();

  // Filter by status: 更新失败 shows retained-cache error item
  await pane.getByRole('group', { name: '按状态筛选规则集' }).getByRole('radio', { name: '更新失败', exact: true }).click();
  await expect(pane.locator('.rule-item-card', { hasText: '流媒体远端集' })).toBeVisible();
  await expect(pane.locator('.rule-item-card', { hasText: 'AI 服务域名' })).toHaveCount(0);

  // Open unified read-only detail modal and verify owning config, SHA-256, lastError & refs
  await pane.locator('.rule-item-card', { hasText: '流媒体远端集' }).locator('button.row-main').click();
  const detailDialog = page.getByRole('dialog');
  await expect(detailDialog).toContainText('当前配置「dog-sub」');
  await expect(detailDialog).toContainText('9f8e7d6c5b4a');
  await expect(detailDialog).toContainText('远端下载 502 Bad Gateway');
  await expect(detailDialog).toContainText('路由规则 0 条 · DNS 分流 1 条');
  await expect(detailDialog.getByRole('button', { name: '编辑路由引用', exact: true })).toBeVisible();
  await expect(detailDialog.getByRole('button', { name: '编辑 DNS 分流引用', exact: true })).toBeVisible();
  await detailDialog.getByRole('button', { name: '关闭', exact: true }).first().click();
  await expect(detailDialog).toHaveCount(0);

  // Reset status filter, filter by source (本地) + search, switch to 路由规则 and back preserving filter state
  await pane.getByRole('group', { name: '按状态筛选规则集' }).getByRole('radio', { name: '全部状态', exact: true }).click();
  await pane.getByRole('group', { name: '按来源筛选规则集' }).getByRole('radio', { name: '本地', exact: true }).click();
  await pane.getByRole('textbox', { name: '搜索规则集' }).fill('公司');
  await expect(pane.locator('.rule-item-card', { hasText: '公司内网域名' })).toBeVisible();
  await expect(pane.locator('.rule-item-card', { hasText: 'AI 服务域名' })).toHaveCount(0);

  const sections = page.getByRole('group', { name: '路由与规则集页面' });
  await sections.getByRole('button', { name: '路由规则', exact: true }).click();
  await assertMutuallyExclusivePane(page, 'routes');
  await sections.getByRole('button', { name: '规则集', exact: true }).click();
  await assertMutuallyExclusivePane(page, 'rule-sets');

  // Filter state and list remain preserved
  await expect(pane.getByRole('textbox', { name: '搜索规则集' })).toHaveValue('公司');
  await expect(pane.locator('.rule-item-card', { hasText: '公司内网域名' })).toBeVisible();
});

test('client-owned rule sets and unified layered route priorities (before/profile/after) work cleanly', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 720 });
  await openRulesTab(page, 'light');

  const pane = page.locator('[data-rules-pane="rule-sets"]');
  await pane.locator('.panel-header').getByRole('button', { name: '新建规则集', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '新建客户端规则集' });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel('规则集标签').fill('corp-internal');
  await dialog.getByLabel('显示名称').fill('公司内网集合');
  await dialog.getByLabel('本地规则条目').fill('starmerx.com\n192.168.1.0/24\n');
  await dialog.getByRole('button', { name: '创建规则集', exact: true }).click();
  await expect(dialog).toHaveCount(0);

  const createdCard = pane.locator('.rule-item-card', { hasText: '公司内网集合' });
  await expect(createdCard).toBeVisible();
  await expect(createdCard).toContainText('2 条');
  await expect(createdCard).toContainText('客户端·本地');

  // Switch to 路由规则 -> unified single-screen layered list (no split scope tabs)
  const sections = page.getByRole('group', { name: '路由与规则集页面' });
  await sections.getByRole('button', { name: '路由规则', exact: true }).click();
  const workspace = page.getByRole('region', { name: '原生路由规则编辑器' });
  await expect(workspace.locator('[data-tier="user_before"]')).toBeVisible();
  await expect(workspace.locator('[data-tier="profile"]')).toBeVisible();
  await expect(workspace.locator('[data-tier="user_after"]')).toBeVisible();
  await expect(workspace.locator('[data-tier="final"]')).toBeVisible();
  await expect(workspace.getByRole('listitem')).toHaveCount(2);

  // Add a before_profile client rule from the top client tier header
  await workspace.getByRole('button', { name: '新建客户端优先规则', exact: true }).click();
  const addDialog = page.getByRole('dialog', { name: '添加路由规则' });
  await addDialog.getByLabel('新建规则匹配值').fill('starmerx.com');
  await addDialog.getByRole('button', { name: '添加到列表', exact: true }).click();
  await expect(workspace.getByRole('listitem')).toHaveCount(3);
  await expect(workspace.getByRole('listitem').nth(0)).toHaveAttribute('data-rule-layer', 'user_before');
  await expect(workspace.getByRole('listitem').nth(0)).toContainText('starmerx.com');

  // Add an after_profile client fallback rule from the bottom client tier header
  await workspace.getByRole('button', { name: '新建客户端兜底规则', exact: true }).click();
  const addFallbackDialog = page.getByRole('dialog', { name: '添加路由规则' });
  await addFallbackDialog.getByLabel('新建规则匹配值').fill('fallback.test');
  await addFallbackDialog.getByRole('button', { name: '添加到列表', exact: true }).click();
  await expect(workspace.getByRole('listitem')).toHaveCount(4);

  // Verify exact top-to-bottom real execution order: before -> profile(2) -> after
  await expect(workspace.getByRole('listitem').nth(0)).toHaveAttribute('data-rule-layer', 'user_before');
  await expect(workspace.getByRole('listitem').nth(1)).toHaveAttribute('data-rule-layer', 'profile');
  await expect(workspace.getByRole('listitem').nth(2)).toHaveAttribute('data-rule-layer', 'profile');
  await expect(workspace.getByRole('listitem').nth(3)).toHaveAttribute('data-rule-layer', 'user_after');
  await expect(workspace.getByRole('listitem').nth(3)).toContainText('fallback.test');

  // Move fallback.test from after_profile to before_profile in detail pane
  await workspace.getByRole('group', { name: '客户端规则生效层级' }).getByRole('radio', { name: '客户端优先（高于配置）', exact: true }).click();
  await expect(workspace.getByRole('listitem').nth(1)).toHaveAttribute('data-rule-layer', 'user_before');
  await expect(workspace.getByRole('listitem').nth(1)).toContainText('fallback.test');

  // Move back to after_profile, save, and confirm persistence
  await workspace.getByRole('group', { name: '客户端规则生效层级' }).getByRole('radio', { name: '客户端兜底（配置之后）', exact: true }).click();
  await expect(workspace.getByRole('listitem').nth(3)).toHaveAttribute('data-rule-layer', 'user_after');

  await workspace.getByRole('button', { name: '保存并应用', exact: true }).click();
  await expect(workspace).toContainText('客户端规则已保存');
  await expect(workspace.getByRole('listitem')).toHaveCount(4);
});
