import { test, expect } from '@playwright/test';

test('unmanaged proxy exposes explicit takeover and reset with duplicate protection', async ({page}) => {
  await page.goto('/?panel=overview&mode=unmanaged');
  await page.getByRole('button',{name:'处理系统代理',exact:true}).click();
  const dialog=page.getByRole('dialog');
  await expect(dialog).toContainText('127.0.0.1:7891');
  await dialog.getByRole('button',{name:/强制接管/}).click();
  await expect(dialog.getByRole('button',{name:/清除系统代理/})).toBeDisabled();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeVisible();
  await expect(page.getByLabel('概览操作')).toHaveText('proxy-takeover');
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole('button',{name:'关闭系统代理',exact:true})).toBeVisible();

  await page.goto('/?panel=overview&mode=unmanaged-stopped');
  await page.getByRole('button',{name:'处理系统代理',exact:true}).click();
  await expect(dialog.getByRole('button',{name:/强制接管/})).toBeDisabled();
  await dialog.getByRole('button',{name:/清除系统代理/}).click();
  await expect(page.getByLabel('概览操作')).toHaveText('proxy-reset');
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole('button',{name:'开启系统代理',exact:true})).toBeVisible();
});

test('proxy recovery keeps a failed operation visible for retry', async ({page}) => {
  await page.goto('/?panel=overview&mode=unmanaged-failure');
  await page.getByRole('button',{name:'处理系统代理',exact:true}).click();
  const dialog=page.getByRole('dialog');
  await dialog.getByRole('button',{name:/清除系统代理/}).click();
  await expect(dialog.getByRole('alert')).toHaveText('系统拒绝修改代理设置');
  await expect(dialog.getByRole('button',{name:/清除系统代理/})).toBeEnabled();
  await expect(dialog).toContainText('127.0.0.1:7891');
});

test('nested policy selection agrees between overview, selector and confirmed details', async ({ page }) => {
  await page.goto('/?panel=overview&mode=nested-policy');
  const shortcut = page.getByRole('button', { name: '查看与切换策略组' });
  await expect(shortcut).toContainText('自动选择 → 新加坡 01');
  await expect(shortcut).toContainText('38 ms');
  await shortcut.click();
  await expect(page.getByRole('button', { name: '节点选择 当前出口' })).toContainText('自动选择 → 新加坡 01 · 38 ms');
  await expect(page.getByRole('dialog')).toContainText('已确认：自动选择 → 新加坡 01 · 最近探测成功');
});

test('professional overview keeps capture controls and one traffic chart with useful details', async ({ page }) => {
  await page.goto('/?panel=overview');
  await expect(page.getByRole('button', { name: '当前配置', exact: true })).toContainText('日常网络配置');
  await expect(page.getByText('实时速率', { exact: true })).toHaveCount(1);
  await expect(page.getByRole('switch', { name: '关闭 TUN 并取消自动恢复' })).toBeChecked();
  await page.getByRole('button', { name: '查看 TUN 接管详情' }).click();
  await expect(page.getByRole('dialog')).toContainText('MTU 1500');
  await page.getByRole('dialog').getByRole('button', { name: '相关设置' }).click();
  await expect(page.getByLabel('概览操作')).toHaveText('tun');
  await page.getByRole('button', { name: '自测通过' }).click();
  await expect(page.getByRole('dialog')).toContainText('控制接口已响应');
});

test('automatic policy groups are read only while selector changes wait for confirmation', async ({ page }) => {
  await page.goto('/?panel=overview');
  await page.getByRole('button', { name: '查看与切换策略组' }).click();
  await expect(page.getByRole('button', { name: '自动选择 当前出口' })).toHaveCount(0);
  const select = page.getByRole('button', { name: '工作网络 当前出口' });
  await select.click(); await page.getByRole('option', { name: '备用节点 · 52 ms', exact: true }).click();
  await expect(select).toBeDisabled();
  await expect(select).toContainText('日本 02');
  await expect(select).toBeEnabled();
  await expect(select).toContainText('备用节点');
  await page.getByRole('button', { name: '节点与测速' }).click();
  await expect(page.getByLabel('概览操作')).toHaveText('nodes');
});

test('unhealthy capture exposes the actual error and an independent disable action', async ({ page }) => {
  await page.goto('/?panel=overview&mode=failure');
  await expect(page.getByRole('region', { name: '需要处理' })).toContainText('默认路由已变化，出口恢复失败');
  await expect(page.getByRole('region', { name: 'TUN 与网络栈' })).toContainText('已开启 · 异常');
  await page.getByRole('button', { name: '关闭 TUN', exact: true }).click();
  await expect(page.getByRole('switch', { name: '开启 TUN', exact: true })).not.toBeChecked();
  await expect(page.getByRole('button', { name: '关闭系统代理', exact: true })).toBeVisible();
});

test('failed profile, mode and TUN requests preserve confirmed control values', async ({ page }) => {
  await page.goto('/?panel=overview&mode=action-failure');
  const profile = page.getByRole('button', { name: '当前配置', exact: true });
  await profile.click(); await page.getByRole('option', { name: '工作配置', exact: true }).click();
  await expect(profile).toBeDisabled(); await expect(profile).toContainText('日常网络配置');
  await expect(page.getByLabel('应用提示').getByRole('alert')).toContainText('内核拒绝');
  await expect(profile).toContainText('日常网络配置');
  await page.getByRole('button', {name:'关闭提示'}).click();
  await page.getByRole('radio', { name: '全局', exact: true }).click();
  await expect(page.getByRole('radio', { name: '规则', exact: true })).toBeChecked();
  await expect(page.getByLabel('应用提示').getByRole('alert')).toContainText('内核拒绝');
  await page.getByRole('button', {name:'关闭提示'}).click();
  await page.getByRole('switch', { name: '关闭 TUN 并取消自动恢复' }).click();
  await expect(page.getByLabel('应用提示').getByRole('alert')).toContainText('内核拒绝');
  await expect(page.getByRole('switch', { name: '关闭 TUN 并取消自动恢复' })).toBeChecked();
});

test('stale state protects traffic and mode changes while preserving managed restart and capture cleanup', async ({ page }) => {
  await page.goto('/?panel=overview&mode=stale');
  await expect(page.getByText('流量采样已过期，等待恢复')).toBeVisible();
  await expect(page.getByRole('region', { name: 'TUN 与网络栈' })).toContainText('状态待确认');
  await expect(page.getByRole('button', { name: '重启内核' })).toBeEnabled();
  await page.getByRole('button', { name: '重启内核' }).click();
  await expect(page.getByLabel('概览操作')).toHaveText('restart');
  await expect(page.getByRole('radio', { name: '全局', exact: true })).toBeDisabled();
  await expect(page.getByRole('button', { name: '关闭系统代理' })).toBeEnabled();
  await expect(page.getByRole('button', { name: '自测通过' })).toHaveCount(0);
});

test('an age-only policy refresh stays neutral without a transient warning banner', async ({ page }) => {
  await page.goto('/?panel=overview&mode=policy-stale');
  await expect(page.getByRole('region', { name: '需要处理' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: '查看与切换策略组' })).toContainText('待内核确认');
  await expect(page.getByRole('button', { name: '自测待确认' })).toBeVisible();
  await page.getByRole('button', { name: '查看与切换策略组' }).click();
  await expect(page.getByRole('button', { name: '工作网络 当前出口' })).toBeDisabled();
});

test('real core card blocks duplicate operations and never restarts an external kernel', async ({ page }) => {
  await page.goto('/?panel=overview&mode=busy');
  await expect(page.getByRole('button', { name: '重启内核' })).toBeDisabled();
  await page.goto('/?panel=overview&mode=external');
  await expect(page.getByRole('button', { name: '外部内核' })).toBeDisabled();
});

test('empty configuration and missing self test stay actionable without green success claims', async ({ page }) => {
  await page.goto('/?panel=overview&mode=empty');
  await expect(page.getByRole('button', { name: '当前配置', exact: true })).toBeDisabled();
  await expect(page.getByRole('button', { name: '自测待确认' })).toBeVisible();
  await page.getByRole('button', { name: '添加代理配置 →' }).click();
  await expect(page.getByLabel('概览操作')).toHaveText('profiles');
});

test('overview fits narrow and dark layouts without horizontal clipping', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 640, height: 850 });
  await page.goto('/?panel=overview');
  await page.getByRole('button', { name: '切换主题' }).click();
  await expect(page.getByRole('button', { name: '查看与切换策略组' })).toBeVisible();
  const overflow = await page.getByLabel('专业运行概览').evaluate(element => element.scrollWidth > element.clientWidth + 1);
  expect(overflow).toBe(false);
  await page.getByLabel('专业运行概览').screenshot({ path: testInfo.outputPath('overview-dark.png') });
});

test('high-frequency overview widgets render cleanly and support dashboard editing, reordering, and reset', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 860 });
  await page.goto('/?panel=overview&mode=v2-widgets');

  await expect(page.getByRole('region', { name: '关键指标速览' })).toBeVisible();
  await expect(page.getByRole('region', { name: '各出站连接分布' })).toContainText('26');
  const dnsCard = page.getByRole('region', { name: 'DNS 查询结果' });
  await expect(dnsCard).toContainText('120');
  await expect(dnsCard.locator('.query-row').first()).toBeVisible();
  await expect(page.getByRole('region', { name: '策略组当前节点' })).toContainText('日本 01 IX');
  // Optional widgets stay hidden by default.
  await expect(page.getByRole('region', { name: '流量排行' })).toHaveCount(0);
  await expect(page.getByRole('region', { name: '节点延迟分布' })).toHaveCount(0);

  const overflowWide = await page.getByLabel('专业运行概览').evaluate((el) => el.scrollWidth > el.clientWidth + 1);
  expect(overflowWide).toBe(false);

  // Verify no KPI card or child (long flagged policy name, sparkline) ever overflows its card border at 960px or 1200px.
  for (const width of [960, 1200]) {
    await page.setViewportSize({ width, height: 860 });
    const cardOverflows = await page.locator('.kpi-card').evaluateAll((cards) =>
      cards.map((card) => {
        const rect = card.getBoundingClientRect();
        const children = Array.from(card.querySelectorAll<HTMLElement>('.kpi-head, .kpi-body, .kpi-target, .spark'));
        const childOverflow = children.some((child) => child.getBoundingClientRect().right > rect.right + 1);
        return { scrollOverflow: card.scrollWidth > card.clientWidth + 1, childOverflow };
      }),
    );
    expect(cardOverflows.length).toBeGreaterThanOrEqual(4);
    for (const item of cardOverflows) {
      expect(item.scrollOverflow).toBe(false);
      expect(item.childOverflow).toBe(false);
    }
  }
  await page.setViewportSize({ width: 1200, height: 860 });

  // Open dashboard editor, hide network summary, enable optional widgets, and save.
  await page.getByRole('button', { name: '编辑仪表盘' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('编辑概览仪表盘');
  await dialog.getByRole('switch', { name: '显示 出口网络与自测' }).click();
  await dialog.getByRole('switch', { name: '显示 流量排行' }).click();
  await dialog.getByRole('switch', { name: '显示 节点延迟分布' }).click();
  await dialog.getByRole('button', { name: '保存布局' }).click();
  await expect(dialog).toHaveCount(0);

  await expect(page.getByRole('region', { name: '网络检查摘要' })).toHaveCount(0);
  await expect(page.getByRole('region', { name: '流量排行' })).toContainText('cdn.jsdelivr.net');
  await expect(page.getByRole('region', { name: '节点延迟分布' })).toContainText('最快 18 ms');

  // Reopen editor and restore defaults.
  await page.getByRole('button', { name: '编辑仪表盘' }).click();
  const editor = page.getByRole('dialog');
  await editor.getByRole('button', { name: '恢复默认' }).click();
  await editor.getByRole('button', { name: '保存布局' }).click();
  await expect(page.getByRole('region', { name: '网络检查摘要' })).toBeVisible();
  await expect(page.getByRole('region', { name: '流量排行' })).toHaveCount(0);
});

test('network reason dialog scrolls its body and keeps actions visible in a short window', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 260 });
  await page.goto('/?panel=overview&mode=failure');
  await page.getByRole('button', { name: '查看原因', exact: true }).click();

  const dialog = page.getByRole('dialog');
  const body = dialog.locator('[data-slot="dialog-body"]');
  const footer = dialog.locator('[data-slot="dialog-footer"]');
  const layout = await dialog.evaluate((element) => {
    const body = element.querySelector<HTMLElement>('[data-slot="dialog-body"]');
    const footer = element.querySelector<HTMLElement>('[data-slot="dialog-footer"]');
    if (!body || !footer) throw new Error('dialog regions are missing');
    const dialogRect = element.getBoundingClientRect();
    const footerRect = footer.getBoundingClientRect();
    return {
      dialogTop: dialogRect.top,
      dialogBottom: dialogRect.bottom,
      viewportHeight: window.innerHeight,
      footerBottom: footerRect.bottom,
      bodyClientHeight: body.clientHeight,
      bodyScrollHeight: body.scrollHeight,
      bodyOverflowY: getComputedStyle(body).overflowY,
    };
  });

  expect(layout.dialogTop).toBeGreaterThanOrEqual(0);
  expect(layout.dialogBottom).toBeLessThanOrEqual(layout.viewportHeight);
  expect(layout.footerBottom).toBeLessThanOrEqual(layout.dialogBottom + 1);
  expect(layout.bodyScrollHeight).toBeGreaterThan(layout.bodyClientHeight);
  expect(layout.bodyOverflowY).toBe('auto');

  await body.evaluate((element) => { element.scrollTop = element.scrollHeight; });
  await expect.poll(() => body.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
  await expect(footer.getByRole('button', { name: '完成', exact: true })).toBeVisible();
});

test('IPv4 preferred without IPv6 keeps a neutral capability detail and no alert banner', async ({page}) => {
  await page.goto('/?panel=overview&mode=ipv4-only-network');
  await expect(page.getByRole('region',{name:'需要处理'})).toHaveCount(0);
  await expect(page.locator('.egress-summary')).toHaveText('IPv4 出口可用');
  await expect(page.getByRole('button',{name:'自测通过'})).toBeVisible();
  await page.getByRole('button',{name:'查看 TUN 接管详情'}).click();
  await expect(page.getByRole('dialog')).toContainText('IPv6');
  await expect(page.getByRole('dialog')).toContainText('不可用');
  await page.goto('/?panel=overview&mode=ipv6-required');
  await expect(page.getByRole('region',{name:'需要处理'})).toContainText('IPv6 出口不可用');
});

test('missing self test uses neutral styling while awaiting evidence', async ({page}) => {
  await page.goto('/?panel=overview&mode=empty');
  const check=page.getByRole('button',{name:'自测待确认'});
  await expect(check).not.toHaveClass(/warning|passed/);
});

for (const failed of [false,true]) test(`system proxy feedback never moves cards or traffic on ${failed ? 'failure' : 'success'}`, async ({page}) => {
  await page.clock.install();
  await page.goto(`/?panel=overview${failed ? '&mode=action-failure' : ''}`);
  const geometry = () => page.locator('.control-grid,.core-card,.mode-card,.feature-card,.traffic-panel').evaluateAll(elements => elements.map(element => {
    const {x,y,width,height}=element.getBoundingClientRect(); return {x,y,width,height};
  }));
  await page.evaluate(() => document.fonts.ready);
  const before=await geometry();
  const unchanged = async () => {
    const after=await geometry();expect(after.length).toBe(before.length);
    after.forEach((rect,i) => { for (const key of ['x','y','width','height'] as const) expect(Math.abs(rect[key]-before[i][key]), JSON.stringify({index:i,key,before:before[i],after:rect})).toBeLessThanOrEqual(1); });
  };
  await page.getByRole('button',{name:'关闭系统代理',exact:true}).click();
  await expect(page.getByRole('button',{name:'切换中',exact:true})).toBeDisabled();
  await unchanged();
  await page.clock.runFor(600);
  await expect(page.getByLabel('应用提示').locator('.toast-item')).toHaveCount(1);
  await expect(page.getByLabel('应用提示')).toContainText(failed ? '内核拒绝' : '设置已生效');
  await expect(page.getByRole('button',{name:failed ? '关闭系统代理' : '开启系统代理',exact:true})).toBeEnabled();
  await unchanged();
  await page.clock.runFor(4200);
  await expect(page.getByLabel('应用提示')).toHaveCount(0);
  await unchanged();
});


test('manual network recovery keeps TUN enabled and does not restart the kernel', async ({page}) => {
  await page.goto('/?panel=overview&mode=failure');
  const retry = page.getByRole('button', {name:'立即重试 TUN 网络恢复'});
  await retry.click();
  await expect(retry).toBeDisabled();
  await expect(page.getByLabel('应用提示')).toContainText('设置已生效');
  await expect(page.getByRole('switch', {name:'关闭 TUN 并取消自动恢复'})).toBeChecked();
  await expect(page.getByLabel('TUN 与网络栈').locator('.feature-main')).toContainText('已开启 · 健康');
});


test('TUN-only overview keeps proxy optional and renders embedded flags with SVG assets', async ({page}) => {
  await page.goto('/?panel=overview&mode=tun-only-flags');
  await expect(page.getByRole('region',{name:'需要处理'})).toHaveCount(0);
  const shortcut=page.getByRole('button',{name:'查看与切换策略组'});
  const flag=shortcut.locator('.fi-jp');
  await expect(flag).toBeVisible();
  expect(await flag.evaluate(el=>getComputedStyle(el).backgroundImage)).toMatch(/jp\.svg|flag-icons-jp/);
  await shortcut.click();
  const chosen=page.getByRole('button',{name:'工作网络 当前出口'});
  await expect(chosen.locator('.fi-us')).toBeVisible();
  await chosen.click();
  await expect(page.getByRole('option').filter({has:page.locator('.fi-us')})).toBeVisible();
});

test('global overview identifies the explicit target and opens the dedicated target view',async({page})=>{
  await page.goto('/?panel=overview&mode=global-target');
  const shortcut=page.getByRole('button',{name:'查看与切换全局出口'});
  await expect(shortcut).toContainText('独立 WireGuard');
  await expect(shortcut).not.toContainText('新加坡');
  await expect(page.getByRole('button',{name:'查看与切换策略组'})).toHaveCount(0);
  await shortcut.click();
  await expect(page.getByLabel('概览操作')).toHaveText('nodes');
});

test('dark mode segmented controls keep recessed track and high-contrast active pill', async ({ page }, testInfo) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 1200, height: 860 });
  await page.goto('/?panel=overview&mode=v2-widgets');
  await page.getByRole('button', { name: '切换主题' }).click();
  await expect(page.locator('html')).toHaveClass(/dark/);
  await expect(page.locator('.mode-segment')).toHaveCSS('background-color', 'rgb(11, 13, 17)');

  const metrics = await page.evaluate(() => {
    const parseRgb = (raw: string): [number, number, number] => {
      const match = raw.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)/);
      if (!match) throw new Error(`unexpected color: ${raw}`);
      return [Number(match[1]), Number(match[2]), Number(match[3])];
    };
    const relLum = ([r, g, b]: [number, number, number]) => {
      const f = (c: number) => {
        const s = c / 255;
        return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const contrast = (a: [number, number, number], b: [number, number, number]) => {
      const la = relLum(a);
      const lb = relLum(b);
      return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
    };

    const card = document.querySelector<HTMLElement>('.mode-card');
    const root = document.querySelector<HTMLElement>('.mode-segment');
    const active = root?.querySelector<HTMLElement>('[data-state="on"]');
    const inactive = root?.querySelector<HTMLElement>('[data-state="off"]');
    if (!card || !root || !active || !inactive) throw new Error('mode segmented control missing');

    const cardBg = parseRgb(getComputedStyle(card).backgroundColor);
    const trackBg = parseRgb(getComputedStyle(root).backgroundColor);
    const activeBg = parseRgb(getComputedStyle(active).backgroundColor);
    const activeFg = parseRgb(getComputedStyle(active).color);
    const inactiveFg = parseRgb(getComputedStyle(inactive).color);

    return {
      cardLum: relLum(cardBg),
      trackLum: relLum(trackBg),
      activeLum: relLum(activeBg),
      activeDeltaRgb: Math.hypot(activeBg[0] - trackBg[0], activeBg[1] - trackBg[1], activeBg[2] - trackBg[2]),
      activeTextContrast: contrast(activeFg, activeBg),
      inactiveTextContrast: contrast(inactiveFg, trackBg),
      activeShadow: getComputedStyle(active).boxShadow,
    };
  });

  // Track must sit recessed (darker than card), and active pill must stand clearly above track.
  expect(metrics.trackLum).toBeLessThan(metrics.cardLum);
  expect(metrics.activeLum).toBeGreaterThan(metrics.trackLum * 4);
  expect(metrics.activeDeltaRgb).toBeGreaterThan(55);
  expect(metrics.activeTextContrast).toBeGreaterThanOrEqual(7);
  expect(metrics.inactiveTextContrast).toBeGreaterThanOrEqual(4.5);
  expect(metrics.activeShadow).not.toBe('none');

  await page.getByLabel('专业运行概览').screenshot({ path: testInfo.outputPath('overview-dark-segmented.png') });
});

test('memory trend card uses calibrated headroom, renders host memory bar, and focuses active host tab on inspect', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1200, height: 920 });
  await page.goto('/?panel=overview&mode=v2-widgets');

  await page.getByRole('button', { name: '编辑仪表盘' }).click();
  const editor = page.getByRole('dialog');
  await editor.getByRole('switch', { name: '显示 内存与进程趋势' }).click();
  await editor.getByRole('button', { name: '保存布局' }).click();
  await expect(editor).toHaveCount(0);

  const memCard = page.getByRole('region', { name: '内存与进程趋势' });
  await expect(memCard).toBeVisible();
  await expect(memCard).toContainText('内核 RSS');
  await expect(memCard).toContainText('上限');
  await expect(memCard).toContainText('宿主机内存');
  await expect(memCard.getByRole('progressbar', { name: '宿主机内存使用率' })).toBeVisible();

  // Verify the RSS curve leaves clear headroom below the top border instead of flattening against it.
  const minY = await memCard.locator('path.line.rss').evaluate((el) => {
    const d = el.getAttribute('d') ?? '';
    const ys = Array.from(d.matchAll(/[ML]\s*[-\d.]+\s+([-\d.]+)/g)).map((m) => Number(m[1]));
    return ys.length ? Math.min(...ys) : -1;
  });
  expect(minY).toBeGreaterThan(14);
  await memCard.screenshot({ path: testInfo.outputPath('memory-trend-light.png') });

  // Verify clicking 查看详情 focuses the active 宿主机负载 tab (not 流量接管).
  await memCard.getByRole('button', { name: '查看详情' }).click();
  const inspectDialog = page.getByRole('dialog');
  await expect(inspectDialog).toBeVisible();
  const hostTab = inspectDialog.getByRole('radio', { name: '宿主机负载', exact: true });
  const captureTab = inspectDialog.getByRole('radio', { name: '流量接管', exact: true });
  await expect(hostTab).toHaveAttribute('data-state', 'on');
  await expect(hostTab).toBeFocused();
  await expect(captureTab).not.toBeFocused();
  await inspectDialog.screenshot({ path: testInfo.outputPath('inspect-host-tab-focus.png') });
  await inspectDialog.getByRole('button', { name: '完成', exact: true }).click();
  await expect(inspectDialog).toHaveCount(0);

  // Dark mode screenshot check.
  await page.getByRole('button', { name: '切换主题' }).click();
  await expect(page.locator('html')).toHaveClass(/dark/);
  await expect(page.locator('.mode-segment')).toHaveCSS('background-color', 'rgb(11, 13, 17)');
  await memCard.screenshot({ path: testInfo.outputPath('memory-trend-dark.png') });
});

test('foreground live traffic samples continuously update TrafficChart SVG paths and totals in Pro overview', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 860 });
  await page.goto('/?panel=mode-overview');
  await page.getByRole('button', { name: '专业视图', exact: true }).click();

  const chart = page.locator('.chart-card');
  await expect(chart).toBeVisible();

  // Verify <defs> precedes <path class="traffic-area"> for WebKit paint-server compatibility.
  const defsOrderOk = await chart.locator('svg.chart-svg').evaluate((svg) => {
    const defs = svg.querySelector('defs');
    const area = svg.querySelector('path.traffic-area');
    if (!defs || !area) return false;
    return Boolean(defs.compareDocumentPosition(area) & Node.DOCUMENT_POSITION_FOLLOWING);
  });
  expect(defsOrderOk).toBe(true);

  const initialDownPath = await chart.locator('path.traffic-line.down').getAttribute('d');
  const initialUpPath = await chart.locator('path.traffic-line.up').getAttribute('d');
  expect(initialDownPath).toBeTruthy();

  await page.evaluate(() => {
    window.dispatchEvent(new CustomEvent('fixture-traffic-sample', {
      detail: { up: 18_000_000, down: 350_000_000, upRate: 420_000, downRate: 2_600_000 },
    }));
  });

  await expect(chart.locator('.stat-val.down')).toHaveText('350.0 MB');
  const nextDownPath = await chart.locator('path.traffic-line.down').getAttribute('d');
  const nextUpPath = await chart.locator('path.traffic-line.up').getAttribute('d');
  expect(nextDownPath).not.toBe(initialDownPath);
  expect(nextUpPath).not.toBe(initialUpPath);

  await page.evaluate(() => {
    window.dispatchEvent(new CustomEvent('fixture-traffic-sample', {
      detail: { up: 21_000_000, down: 362_000_000, upRate: 1_500_000, downRate: 6_400_000 },
    }));
  });

  await expect(chart.locator('.stat-val.down')).toHaveText('362.0 MB');
  await expect(chart.locator('.chart-subtitle')).toContainText('MB/s');
  const thirdDownPath = await chart.locator('path.traffic-line.down').getAttribute('d');
  expect(thirdDownPath).not.toBe(nextDownPath);
});

test('outbound device health groups WireGuard peers by endpoint tag, aligns alert naming, expands multi-CIDRs, and preserves state on live refresh', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1000, height: 820 });
  await page.goto('/?panel=overview&mode=outbound-health');

  // Health alert bar uses consistent 1-based Peer 2 (zero-based peerIndex 1), not filtered row index.
  const issueBar = page.getByRole('region', { name: '需要处理' });
  await expect(issueBar).toContainText('出站设备健康异常');
  await expect(issueBar).toContainText('MacHome Peer 2 端点地址解析失败');
  await expect(issueBar).not.toContainText('OfficeWG');
  await expect(issueBar).not.toContainText(btoa('x'.repeat(32)));

  await issueBar.getByRole('button', { name: '查看原因', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('radio', { name: '网络出口', exact: true })).toHaveAttribute('data-state', 'on');

  // Grouped cards: never render flat MacHome#0 / MacHome#1 / MacHome#2 headers.
  await expect(dialog).not.toContainText('MacHome#0');
  await expect(dialog).not.toContainText('MacHome#1');
  await expect(dialog).not.toContainText('MacHome#2');

  const macCard = dialog.locator('.outbound-group-card[data-endpoint-tag="MacHome"]');
  const officeCard = dialog.locator('.outbound-group-card[data-endpoint-tag="OfficeWG"]');
  await expect(macCard).toHaveCount(1);
  await expect(officeCard).toHaveCount(1);

  // Collapsed header still surfaces Peer count and attention/fault summary; awaiting_handshake is not an error.
  const macTrigger = macCard.locator('.outbound-group-trigger');
  const officeTrigger = officeCard.locator('.outbound-group-trigger');
  await expect(macTrigger).toHaveAttribute('aria-expanded', 'false');
  await expect(macTrigger).toContainText('MacHome');
  await expect(macTrigger).toContainText('WireGuard');
  await expect(macTrigger).toContainText('3 个 Peer');
  await expect(macTrigger).toContainText('1 个端点未解析');
  await expect(macTrigger).toContainText('1 个等待握手');
  await expect(macCard).toHaveClass(/is-error/);
  await expect(macCard.locator('.outbound-peer-row')).toHaveCount(0);

  await expect(officeTrigger).toHaveAttribute('aria-expanded', 'false');
  await expect(officeTrigger).toContainText('OfficeWG');
  await expect(officeTrigger).toContainText('1 个 Peer');
  await expect(officeTrigger).toContainText('1 个等待握手');
  await expect(officeTrigger).not.toContainText('WireGuard');
  await expect(officeCard).not.toHaveClass(/is-error/);

  // Expand MacHome and verify original zero-based peerIndex ordering (0, 1, 2).
  await macTrigger.click();
  await expect(macTrigger).toHaveAttribute('aria-expanded', 'true');
  const rows = macCard.locator('.outbound-peer-row');
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0)).toHaveAttribute('data-peer-index', '0');
  await expect(rows.nth(1)).toHaveAttribute('data-peer-index', '1');
  await expect(rows.nth(2)).toHaveAttribute('data-peer-index', '2');

  await expect(rows.nth(0)).toContainText('Home-MBP');
  await expect(rows.nth(0)).toContainText('10.0.0.1/32');
  await expect(rows.nth(0)).toContainText('近期收到认证数据');
  await expect(rows.nth(0)).toContainText('握手 1 分钟前 · 认证包 5 秒前');

  await expect(rows.nth(1)).toContainText('Peer 2');
  await expect(dialog).not.toContainText(btoa('x'.repeat(32)));
  await expect(rows.nth(1)).toContainText('10.0.0.4/32');
  await expect(rows.nth(1)).toContainText('+2 个网段');
  await expect(rows.nth(1)).toContainText('连接退化');
  await expect(rows.nth(1)).toContainText('端点解析失败');

  await expect(rows.nth(2)).toContainText('Peer 3');
  await expect(rows.nth(2)).toContainText('10.0.0.2/32');
  await expect(rows.nth(2)).toContainText('等待握手');
  await expect(rows.nth(2)).toContainText('握手 暂无记录 · 认证包 暂无记录');

  // Expand multi-CIDR Allowed IPs on Peer 2 without duplicating the first CIDR.
  await rows.nth(1).getByRole('button', { name: '+2 个网段' }).click();
  await expect(rows.nth(1).getByRole('button', { name: '收起网段' })).toHaveAttribute('aria-expanded', 'true');
  await expect(rows.nth(1).locator('.outbound-ip-chip')).toHaveCount(3);
  await expect(rows.nth(1)).toContainText('192.168.50.0/24');
  await expect(rows.nth(1)).toContainText('fd00:1::/64');

  // Live refresh updates peer states & ages in-place without resetting expanded/collapsed state.
  await page.evaluate(() => {
    window.dispatchEvent(new CustomEvent('fixture-outbound-refresh'));
  });
  await expect(macTrigger).toHaveAttribute('aria-expanded', 'true');
  await expect(officeTrigger).toHaveAttribute('aria-expanded', 'false');
  await expect(rows.nth(1).getByRole('button', { name: '收起网段' })).toHaveAttribute('aria-expanded', 'true');
  await expect(rows.nth(0)).toContainText('握手 8 秒前 · 认证包 2 秒前');
  await expect(rows.nth(2)).toContainText('近期已握手');
  await expect(rows.nth(2)).toContainText('握手 12 秒前 · 认证包 18 秒前');
  await expect(macTrigger).not.toContainText('等待握手');

  // Expand unmapped OfficeWG: shows fallback Peer 1 with no Allowed IPs leaked from MacHome.
  await officeTrigger.click();
  const officeRow = officeCard.locator('.outbound-peer-row');
  await expect(officeRow).toHaveCount(1);
  await expect(officeRow).toContainText('Peer 1');
  await expect(officeRow).toContainText('等待握手');
  await expect(officeRow.locator('.outbound-ip-chip')).toHaveCount(0);

  // Ensure no horizontal overflow in the dialog.
  const dialogOverflow = await dialog.locator('[data-slot="dialog-body"]').evaluate((el) => el.scrollWidth > el.clientWidth + 1);
  expect(dialogOverflow).toBe(false);
  await dialog.screenshot({ path: testInfo.outputPath('outbound-health-grouped.png') });
});
