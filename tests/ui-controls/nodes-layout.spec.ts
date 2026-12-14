import { test, expect, type Page } from '@playwright/test';

async function readToolbarLayout(page: Page) {
  return page.evaluate(() => {
    const rect = (selector: string) => {
      const value = (document.querySelector(selector) as HTMLElement).getBoundingClientRect();
      return {left: value.left, right: value.right, top: value.top, bottom: value.bottom, width: value.width, height: value.height};
    };
    const toolbar = document.querySelector('.node-toolbar') as HTMLElement;
    const actions = document.querySelector('.toolbar-actions') as HTMLElement;
    return {
      toolbar: rect('.node-toolbar'),
      identity: rect('.toolbar-left'),
      controls: rect('.toolbar-right'),
      search: rect('.search-wrap'),
      actions: rect('.toolbar-actions'),
      toolbarOverflow: toolbar.scrollWidth - toolbar.clientWidth,
      actionOverflow: actions.scrollWidth - actions.clientWidth,
      documentOverflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    };
  });
}

test('node toolbar keeps its controls inside the panel at compact desktop widths', async ({ page }) => {
  for (const width of [902, 760, 620]) {
    await page.setViewportSize({ width, height: 750 });
    await page.goto('/?panel=nodes&layout=compact');
    await expect(page.locator('.node-toolbar')).toBeVisible();
    await expect(page.getByRole('button', {name: '测试全部节点延迟'})).toBeVisible();
    await expect(page.getByRole('button', {name: '测试全部节点延迟'})).toHaveText('');

    const layout = await readToolbarLayout(page);
    expect(layout.toolbarOverflow).toBeLessThanOrEqual(0);
    expect(layout.actionOverflow).toBeLessThanOrEqual(0);
    expect(layout.documentOverflow).toBeLessThanOrEqual(0);
    expect(layout.controls.left).toBeGreaterThanOrEqual(layout.toolbar.left);
    expect(layout.controls.right).toBeLessThanOrEqual(layout.toolbar.right);
    expect(layout.actions.right).toBeLessThanOrEqual(layout.toolbar.right);
    expect(layout.search.width).toBeGreaterThanOrEqual(100);
  }
});

test('single outbound probe stays on its own node card', async ({ page }) => {
  await page.goto('/?panel=nodes&probe=single');
  const target = page.getByRole('button', {name: '测试 node-a 延迟'});
  await expect(target).toBeDisabled();
  await expect(target.locator('.animate-spin')).toBeVisible();
  await expect(page.getByRole('button', {name: '测试 node-b 延迟'})).toBeEnabled();
  await expect(page.getByRole('button', {name: '测试全部节点延迟'})).toBeVisible();
  await expect(page.getByRole('button', {name: '停止全部节点测速'})).toHaveCount(0);
  await expect(page.getByRole('status', {name: /节点测速进度/})).toHaveCount(0);
});

test('large probe progress floats at bottom-right without leaving a blank slot or squeezing the toolbar', async ({ page }) => {
  for (const width of [902, 760, 620]) {
    await page.setViewportSize({width, height: 750});
    await page.goto('/?panel=nodes&layout=compact&probe=large');

    const stop = page.getByRole('button', {name: '停止全部节点测速'});
    await expect(stop).toBeVisible();
    await expect(stop).toHaveText('');
    const pill = page.getByRole('status', {name: '节点测速进度 987/1234'});
    await expect(pill).toBeVisible();
    await expect(pill).toContainText('987/1234');

    const layout = await readToolbarLayout(page);
    const pillBox = await pill.evaluate((element) => element.getBoundingClientRect());
    const panelBox = await page.locator('.node-panel').evaluate((element) => element.getBoundingClientRect());
    expect(pillBox.right).toBeLessThanOrEqual(panelBox.right);
    expect(pillBox.bottom).toBeLessThanOrEqual(panelBox.bottom);
    expect(pillBox.top).toBeGreaterThan(layout.toolbar.bottom);
    expect(layout.toolbarOverflow).toBeLessThanOrEqual(0);
    expect(layout.actionOverflow).toBeLessThanOrEqual(0);
    expect(layout.actions.right).toBeLessThanOrEqual(layout.toolbar.right);
  }
});

test('visual delay sort is available on selector groups and reorders cards without changing config order', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await page.goto('/?panel=profiles-shell&layout=compact&card-contents');
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '节点', exact: true }).click();

  const sortBtn = page.getByRole('button', { name: '按节点延迟排序' });
  await expect(sortBtn).toBeVisible();
  await expect(sortBtn).toHaveAttribute('aria-pressed', 'false');

  // Default order starts with shadowsocks (483ms), then offline (0), mieru (2700ms), hysteria2 (13240ms), trojan (offline), vmess (42ms default)
  const before = await page.locator('.grid-card-name').allInnerTexts();
  await sortBtn.click();

  const activeSortBtn = page.getByRole('button', { name: '恢复节点配置顺序' });
  await expect(activeSortBtn).toHaveAttribute('aria-pressed', 'true');
  const after = await page.locator('.grid-card-name').allInnerTexts();
  // Fastest measured reachable node rises to the top; offline nodes sink to the bottom
  expect(after[0]).not.toBe(before[0]);
  expect(after.slice(-2)).toEqual(expect.arrayContaining(['日本 IX [0x01] [Lite]', '日本 TR [01] [Lite]']));

  // Toggling back restores exact original configured order
  await activeSortBtn.click();
  await expect(page.locator('.grid-card-name')).toHaveText(before);
});

test('selecting a scrolled-down node preserves scroll position in grid and list views even if configRevision advances', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await page.goto('/?panel=profiles-shell&layout=compact&many-nodes&bump-revision-on-select');
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '节点', exact: true }).click();

  // Grid view
  const grid = page.locator('.node-grid');
  await expect(grid.locator('.grid-card')).toHaveCount(36);
  const gridScrollBefore = await grid.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
    return el.scrollTop;
  });
  expect(gridScrollBefore).toBeGreaterThan(200);

  const lastGridCard = grid.locator('.grid-card', { hasText: '节点 36' });
  await lastGridCard.click();
  await expect(lastGridCard).toHaveClass(/active/);

  const gridScrollAfter = await grid.evaluate((el) => el.scrollTop);
  expect(Math.abs(gridScrollAfter - gridScrollBefore)).toBeLessThanOrEqual(2);

  // List view
  await page.getByTitle('列表视图').click();
  const list = page.locator('.node-list-scroll');
  await expect(list.locator('.node-row')).toHaveCount(36);
  const listScrollBefore = await list.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
    return el.scrollTop;
  });
  expect(listScrollBefore).toBeGreaterThan(200);

  const targetRow = list.locator('.node-row', { hasText: '节点 35' }).locator('.node-main');
  await targetRow.click();
  await expect(list.locator('.node-row', { hasText: '节点 35' })).toHaveClass(/active/);

  const listScrollAfter = await list.evaluate((el) => el.scrollTop);
  expect(Math.abs(listScrollAfter - listScrollBefore)).toBeLessThanOrEqual(2);
});

test('compact card density is not widened to solve toolbar pressure', async ({ page }) => {
  await page.setViewportSize({width: 886, height: 750});
  await page.goto('/?panel=nodes&layout=compact');
  await expect(page.locator('.node-grid')).toBeVisible();

  const layout = await page.evaluate(() => {
    const grid = document.querySelector('.node-grid') as HTMLElement;
    const sidebar = document.querySelector('.group-sidebar') as HTMLElement;
    return {
      columns: getComputedStyle(grid).gridTemplateColumns.split(' ').length,
      sidebarWidth: sidebar.getBoundingClientRect().width,
    };
  });
  expect(layout.columns).toBeGreaterThanOrEqual(3);
  expect(layout.sidebarWidth).toBe(168);
});

test('node cards have uniform height across protocol badges, long names, and tunnel addresses', async ({ page }, testInfo) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/?panel=profiles-shell&layout=compact&endpoints=wireguard&mode=wg-in-group&theme=dark');
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '节点', exact: true }).click();
  const cards = page.locator('.grid-card');
  await expect(cards.first()).toBeVisible();
  await expect(page.getByText(/本机 IP 10\.0\.0\.2/)).toBeVisible();
  await expect(cards.getByText('UDP', { exact: true })).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  const boxes = await cards.evaluateAll(items => items.map(card => ({
    height: card.getBoundingClientRect().height,
    overflow: card.scrollHeight - card.clientHeight,
  })));
  expect(boxes.length).toBeGreaterThan(3);
  expect(new Set(boxes.map(box => box.height)).size).toBe(1);
  expect(boxes.every(box => box.overflow === 0)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath('nodes-dark.png'), animations: 'disabled' });
});

test('node card labels and probe results use independent full-width rows', async ({ page }, testInfo) => {
  await page.emulateMedia({reducedMotion:'reduce'});
  for (const [width, theme] of [[900, 'light'], [620, 'dark']] as const) {
    await page.setViewportSize({width, height:650});
    await page.goto(`/?panel=profiles-shell&layout=compact&card-contents&theme=${theme}`);
    await page.getByRole('navigation', {name:'主导航'}).getByRole('tab', {name:'节点', exact:true}).click();
    const cards = page.locator('.grid-card-wrap');
    await expect(cards).toHaveCount(6);
    await expect(cards.first().locator('.grid-card')).toBeEnabled();
    await expect(cards.locator('[title="上次测速失败"]').first()).toBeVisible();
    await expect(cards.getByText('TLS', {exact:true})).toBeVisible();
    await expect(cards.getByText('QUIC', {exact:true})).toBeVisible();

    const positions = await cards.evaluateAll(items => items.map(card => {
      const rect = (selector: string) => card.querySelector(selector)!.getBoundingClientRect();
      const frame = card.getBoundingClientRect();
      const header = rect('.grid-card-header');
      const badges = rect('.grid-badges');
      const footer = rect('.grid-history-trigger');
      const result = rect('.grid-card-result');
      return {
        height: (card as HTMLElement).offsetHeight,
        overflow: card.scrollHeight - card.clientHeight,
        buttonOverflow: card.querySelector('.grid-card')!.scrollHeight - card.querySelector('.grid-card')!.clientHeight,
        left: badges.left - frame.left,
        timeLeft: rect('.grid-probe-time').left - frame.left,
        right: frame.right - result.right,
        bottom: frame.bottom - footer.bottom,
        separated: header.bottom <= badges.top && badges.bottom <= footer.top,
      };
    }));
    expect(new Set(positions.map(item => item.height)).size).toBe(1);
    for (const position of positions) {
      expect(position.overflow).toBe(0);
      expect(position.buttonOverflow).toBe(0);
      expect(position.separated).toBe(true);
      expect(position.timeLeft).toBeCloseTo(position.left, 1);
      expect(position.right).toBeCloseTo(position.left, 1);
      expect(position.bottom).toBeCloseTo(9, 1);
    }
    await page.screenshot({path:testInfo.outputPath(`node-card-rows-${theme}.png`),animations:'disabled'});
  }
});
