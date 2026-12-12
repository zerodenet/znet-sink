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

test('large probe progress has a fixed slot and does not squeeze the toolbar', async ({ page }) => {
  for (const width of [902, 760, 620]) {
    await page.setViewportSize({width, height: 750});
    await page.goto('/?panel=nodes&layout=compact&probe=large');

    const stop = page.getByRole('button', {name: '停止全部节点测速'});
    await expect(stop).toBeVisible();
    await expect(stop).toHaveText('');
    await expect(page.getByRole('status', {name: '节点测速进度 987/1234'})).toContainText('987/1234');

    const layout = await readToolbarLayout(page);
    const progressWidth = await page.locator('.probe-progress').evaluate((element) => element.getBoundingClientRect().width);
    expect(progressWidth).toBe(96);
    expect(layout.toolbarOverflow).toBeLessThanOrEqual(0);
    expect(layout.actionOverflow).toBeLessThanOrEqual(0);
    expect(layout.actions.right).toBeLessThanOrEqual(layout.toolbar.right);
  }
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
