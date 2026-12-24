import { test, expect } from '@playwright/test';

test('actual Lite and Pro overviews share mode choice, active configuration and kernel cumulative totals', async ({ page }) => {
  await page.goto('/?panel=mode-overview');
  await expect(page.getByRole('status', {name:'代理运行状态'})).toContainText('系统代理与 TUN 已开启');
  await expect(page.locator('.lite-entry-current').first()).toHaveText('日常网络配置');
  await expect(page.locator('.lite-total-up')).toContainText('13.0 MB');
  await expect(page.locator('.lite-total-down')).toContainText('322.0 MB');
  await expect(page.locator('.lite-total-traffic')).toContainText('335.0 MB');
  await page.getByRole('radio', {name:'全局',exact:true}).click();
  await page.getByRole('button', {name:'专业视图',exact:true}).click();
  await expect(page.getByRole('radio', {name:'全局',exact:true})).toBeChecked();
  await expect(page.locator('.chart-stats .stat-val.up')).toHaveText('13.0 MB');
  await expect(page.locator('.chart-stats .stat-val.down')).toHaveText('322.0 MB');
  await page.getByRole('button', {name:'当前配置',exact:true}).click();
  await page.getByRole('option', {name:'工作配置',exact:true}).click();
  await expect(page.getByRole('button', {name:'当前配置',exact:true})).toContainText('工作配置');
  await page.getByRole('button', {name:'简约视图',exact:true}).click();
  await expect(page.locator('.lite-entry-current').first()).toHaveText('工作配置');
  await expect(page.getByRole('radio', {name:'全局',exact:true})).toBeChecked();
  await expect(page.locator('.lite-total-up')).toContainText('13.0 MB');
  await expect(page.locator('.lite-total-down')).toContainText('322.0 MB');
});

test('stale observations disable mode changes in both views while capture cleanup stays available', async ({ page }) => {
  await page.goto('/?panel=mode-overview');
  await page.getByRole('button', {name:'状态过期',exact:true}).click();
  await expect(page.getByRole('status', {name:'代理运行状态'})).toContainText('运行状态待确认');
  await expect(page.getByRole('radio', {name:'全局',exact:true})).toBeDisabled();
  await expect(page.getByRole('button', {name:'关闭代理',exact:true})).toBeEnabled();
  await expect(page.locator('.lite-live-rates')).toHaveText(/—.*—/);
  await expect(page.locator('.lite-total-up')).toContainText('—');
  await expect(page.locator('.lite-total-down')).toContainText('—');
  await page.getByRole('button', {name:'专业视图',exact:true}).click();
  await expect(page.getByRole('radio', {name:'全局',exact:true})).toBeDisabled();
  await expect(page.getByRole('button', {name:'重启内核',exact:true})).toBeEnabled();
  await expect(page.getByText('内核未就绪，暂停展示实时速率', {exact:true})).toBeVisible();
});

test('partial and unhealthy capture remain visible and Lite power closes the existing path', async ({ page }) => {
  for (const scenario of ['partial','failure']) {
    await page.goto(`/?panel=mode-overview&mode=${scenario}`);
    await expect(page.getByRole('status', {name:'代理运行状态'})).toContainText(scenario === 'partial' ? '仅 TUN 已开启' : 'TUN 运行异常');
    await page.getByRole('button', {name:'关闭代理',exact:true}).click();
    await expect(page.getByLabel('模式操作')).toHaveText('disconnect');
    await expect(page.getByRole('status', {name:'代理运行状态'})).toContainText('代理已关闭');
  }
});

test('unsupported modes and expired rate samples have the same presentation boundaries', async ({ page }) => {
  await page.goto('/?panel=mode-overview&mode=limited');
  await expect(page.getByRole('radio', {name:'全局',exact:true})).toBeDisabled();
  await page.getByRole('button', {name:'采样过期',exact:true}).click();
  await expect(page.locator('.lite-live-rates')).toHaveText(/—.*—/);
  await expect(page.locator('.lite-total-up')).toContainText('—');
  await expect(page.locator('.lite-total-down')).toContainText('—');
  await page.getByRole('button', {name:'专业视图',exact:true}).click();
  await expect(page.getByRole('radio', {name:'全局',exact:true})).toBeDisabled();
  await expect(page.getByText('流量采样已过期，等待恢复', {exact:true})).toBeVisible();
  await expect(page.locator('.chart-stats .stat-val.up')).toHaveText('—');
  await expect(page.locator('.chart-stats .stat-val.down')).toHaveText('—');
  await page.goto('/?panel=mode-overview&mode=busy');
  await expect(page.getByRole('button', {name:'关闭代理',exact:true})).toBeDisabled();
  await page.getByRole('button', {name:'专业视图',exact:true}).click();
  await expect(page.getByRole('button', {name:'重启内核',exact:true})).toBeDisabled();
});

test('unconfirmed mode changes remain visible and preserve the confirmed selection in both views', async ({ page }) => {
  await page.goto('/?panel=mode-overview&mode=mode-failure');
  for (const view of ['简约视图', '专业视图']) {
    await page.getByRole('button', {name:view,exact:true}).click();
    await page.getByRole('radio', {name:'全局',exact:true}).click();
    await expect(page.getByText('模式请求已提交，但尚未确认生效，请重新检查', {exact:true})).toBeVisible();
    await expect(page.getByRole('radio', {name:'规则',exact:true})).toBeChecked();
  }
});

test('rejected Lite source selection keeps the actual active source and Pro configuration', async ({ page }) => {
  await page.goto('/?panel=mode-overview&mode=source-failure');
  const source = page.getByRole('button', {name:'切换配置来源'});
  await expect(source).toContainText('日常网络配置');
  await source.click();
  await page.getByRole('option', {name:'工作配置',exact:true}).click();
  await expect(source).toContainText('日常网络配置');
  await page.getByRole('button', {name:'专业视图',exact:true}).click();
  await expect(page.getByRole('button', {name:'当前配置',exact:true})).toContainText('日常网络配置');
});

test('both views agree on optional IPv6 and required IPv6 failure', async ({page}) => {
  for (const required of [false,true]) {
    await page.goto(`/?panel=mode-overview&mode=${required ? 'ipv6-required' : 'ipv4-only-network'}`);
    await expect(page.getByRole('status',{name:'代理运行状态'})).toContainText(required ? 'TUN 运行异常' : '系统代理与 TUN 已开启');
    await page.getByRole('button',{name:'专业视图',exact:true}).click();
    if (required) await expect(page.getByRole('region',{name:'需要处理'})).toContainText('IPv6 出口不可用');
    else { await expect(page.getByRole('region',{name:'需要处理'})).toHaveCount(0); await expect(page.locator('.egress-summary')).toHaveText('IPv4 出口可用'); }
    await page.getByRole('button',{name:'简约视图',exact:true}).click();
    await expect(page.getByRole('status',{name:'代理运行状态'})).toContainText(required ? 'TUN 运行异常' : '系统代理与 TUN 已开启');
  }
});


test('Lite can retry a failed TUN without turning capture off', async ({page}) => {
  await page.goto('/?panel=mode-overview&mode=failure');
  await page.getByRole('button',{name:'立即重试 TUN 网络恢复'}).click();
  await expect(page.getByLabel('模式操作')).toHaveText('tun-recover');
  await expect(page.getByRole('status',{name:'代理运行状态'})).toContainText('系统代理与 TUN 已开启');
  await expect(page.getByRole('button',{name:'关闭代理',exact:true})).toBeEnabled();
});


test('Lite recovery has pending feedback and prevents duplicate or conflicting operations', async ({page}, testInfo) => {
  await page.addInitScript(() => {
    (window as any).recoveryRequests=[];
    window.addEventListener('fixture-recovery-request', event => (window as any).recoveryRequests.push((event as CustomEvent).detail));
  });
  await page.goto('/?panel=mode-overview&mode=failure&recovery-pending=1');
  const retry = page.getByRole('button',{name:'立即重试 TUN 网络恢复'});
  await expect(retry).toHaveText('重试恢复');
  await page.locator('.lite-root').screenshot({path:testInfo.outputPath('lite-recovery-warning.png')});
  await retry.click();
  await expect(retry).toBeDisabled();
  await expect(retry).toHaveAttribute('aria-busy','true');
  await expect(retry).toHaveText('恢复中…');
  await expect(page.getByRole('button',{name:'关闭代理',exact:true})).toBeDisabled();
  await expect(page.getByRole('radio',{name:'全局',exact:true})).toBeDisabled();
  await expect(page.getByRole('button',{name:'切换配置来源'})).toBeDisabled();
  await retry.evaluate(button => (button as HTMLButtonElement).click());
  expect(await page.evaluate(() => (window as any).recoveryRequests)).toEqual([{count:1,options:{notify:false}}]);
  await page.locator('.lite-root').screenshot({path:testInfo.outputPath('lite-recovery-pending.png')});
  await page.evaluate(() => window.dispatchEvent(new Event('fixture-finish-recovery')));
  await expect(retry).toBeEnabled();
  await expect(retry).toHaveAttribute('aria-busy','false');
  await expect(page.getByRole('status',{name:'代理运行状态'})).toContainText('系统代理与 TUN 已开启');
  await expect(page.locator('.lite-recovery-feedback.success')).toHaveText('TUN 路由检查通过');
});

for (const [scenario, message] of [['recovery-rejected','出口恢复失败，请检查本地网络'], ['recovery-error','控制接口暂时不可用']]) {
  test(`Lite recovery keeps the confirmed state and exposes failure: ${scenario}`, async ({page}) => {
    await page.goto(`/?panel=mode-overview&mode=${scenario}`);
    const retry = page.getByRole('button',{name:'立即重试 TUN 网络恢复'});
    await retry.click();
    await expect(page.getByRole('alert')).toHaveText(message);
    await expect(retry).toBeEnabled();
    await expect(page.getByRole('status',{name:'代理运行状态'})).toContainText('TUN 运行异常');
    await expect(page.locator('.lite-recovery-feedback.success')).toHaveCount(0);
  });
}

test('Lite capture controls remain compact and keyboard accessible', async ({page}, testInfo) => {
  await page.goto('/?panel=mode-overview');
  const retry = page.getByRole('button',{name:'立即重试 TUN 网络恢复'});
  for (const width of [900, 420]) {
    await page.setViewportSize({width,height:720});
    await expect(retry).toBeVisible();
    await expect(page.locator('.lite-capture-badge.healthy')).toHaveText('系统代理与 TUN 已开启');
    expect(await page.locator('.lite-capture-state').evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.locator('.lite-root').screenshot({path:testInfo.outputPath(`lite-capture-${width}.png`)});
  }
  await retry.focus();
  await retry.press('Enter');
  await expect(page.getByLabel('模式操作')).toHaveText('tun-recover');
  await expect(page.locator('.lite-recovery-feedback.success')).toBeVisible();
});


test('overview cumulative counters and rates agree across updates, counter resets and mode switches', async ({page}) => {
  await page.goto('/?panel=mode-overview');
  for (const sample of [
    {up:1_180_000_000,down:3_590_000_000,upRate:193_000,downRate:32_000,upText:'1.18 GB',downText:'3.59 GB',upSpeed:'193 KB/s',downSpeed:'32.0 KB/s'},
    {up:128,down:0,upRate:64,downRate:0,upText:'128 B',downText:'0 B',upSpeed:'<1 KB/s',downSpeed:'0 KB/s'},
  ]) {
    await page.getByRole('button',{name:'简约视图',exact:true}).click();
    await page.evaluate(sample => window.dispatchEvent(new CustomEvent('fixture-traffic-sample',{detail:sample})),sample);
    await expect(page.locator('.lite-total-up')).toContainText(sample.upText);
    await expect(page.locator('.lite-total-down')).toContainText(sample.downText);
    await expect(page.locator('.lite-live-up')).toContainText(sample.upSpeed);
    await expect(page.locator('.lite-live-down')).toContainText(sample.downSpeed);
    await page.getByRole('button',{name:'专业视图',exact:true}).click();
    await expect(page.locator('.chart-stats .stat-val.up')).toHaveText(sample.upText);
    await expect(page.locator('.chart-stats .stat-val.down')).toHaveText(sample.downText);
    const kpis = page.getByRole('region',{name:'关键指标速览'}).locator('.kpi-card');
    await expect(kpis.nth(0).locator('.kpi-val')).toHaveText(sample.downSpeed);
    await expect(kpis.nth(1).locator('.kpi-val')).toHaveText(sample.upSpeed);
  }
});

test('overview and policy choices share automatic probes without changing manual selections', async ({page}) => {
  await page.goto('/?panel=mode-overview&mode=shared-probe');
  await page.getByRole('button',{name:'专业视图',exact:true}).click();
  const shortcut=page.getByRole('button',{name:'查看与切换策略组'});
  await expect(shortcut).toContainText('节点选择 → 自动选择 → US');
  await expect(shortcut).toContainText('356 ms');
  await shortcut.click();
  const dialog=page.getByRole('dialog');
  const youtube=dialog.locator('.policy-edit').filter({has:page.locator('.policy-name strong',{hasText:'YouTube'})});
  const manual=dialog.locator('.policy-edit').filter({has:page.locator('.policy-name strong',{hasText:'AI Suite'})});
  await expect(youtube.getByRole('button',{name:'YouTube 当前出口'})).toContainText('356 ms');
  await expect(manual.getByRole('button',{name:'AI Suite 当前出口'})).toContainText('US · 356 ms');
  await expect(manual).toContainText('最近探测成功');
  await expect(manual.locator('.policy-name')).toContainText('可切换');
  await page.evaluate(() => {
    const checked=Date.now();
    window.dispatchEvent(new CustomEvent('fixture-policies',{detail:[
      {name:'YouTube',kind:'selector',selected:'节点选择',outbounds:[{tag:'节点选择',type:'selector'}]},
      {name:'节点选择',kind:'selector',selected:'自动选择',outbounds:[{tag:'自动选择',type:'urltest'}]},
      {name:'AI Suite',kind:'selector',selected:'US',outbounds:[{tag:'US',type:'unknown'}]},
      {name:'自动选择',kind:'urltest',selected:'JP',outbounds:[{tag:'US',type:'unknown',alive:false,lastCheckedUnixMs:checked},{tag:'JP',type:'unknown',alive:true,delayMs:20,lastCheckedUnixMs:checked}]},
    ]}));
  });
  await expect(youtube.getByRole('button',{name:'YouTube 当前出口'})).toContainText('节点选择 → 自动选择 → JP · 20 ms');
  await expect(manual.getByRole('button',{name:'AI Suite 当前出口'})).toContainText('US · 探测失败');
  await expect(manual).toContainText('最近探测失败');
  await expect(manual).not.toContainText('356 ms');
  await dialog.getByRole('button',{name:'完成',exact:true}).click();
  await expect(shortcut).toContainText('US');
  await expect(shortcut).toContainText('探测失败');
});


test('Lite keeps proxy reset available even during normal capture', async ({page}) => {
  await page.goto('/?panel=mode-overview');
  await page.getByRole('button',{name:'重置代理',exact:true}).click();
  const dialog=page.getByRole('dialog');
  await expect(dialog).toHaveCount(1);
  await dialog.getByRole('button',{name:/清除系统代理/}).click();
  await expect(page.getByLabel('模式操作')).toHaveText('proxy-reset');
  await expect(dialog.getByRole('button',{name:/清除系统代理/})).toBeDisabled();
  await expect(page.getByRole('button',{name:'重置代理',exact:true})).toBeDisabled();
  await page.keyboard.press('Escape');await expect(dialog).toBeVisible();
  await page.evaluate(()=>window.dispatchEvent(new Event('fixture-finish-reset')));
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole('status',{name:'代理运行状态'})).toContainText('仅 TUN 已开启');
  await expect(page.getByRole('button',{name:'重置代理',exact:true})).toBeEnabled();
});

for (const scenario of ['proxy-stopped','proxy-unknown','proxy-reset-failure']) {
  test(`Lite reset remains actionable for ${scenario}`,async ({page}) => {
    await page.goto(`/?panel=mode-overview&mode=${scenario}`);
    const reset=page.getByRole('button',{name:'重置代理',exact:true});
    await expect(reset).toBeEnabled();await reset.click();
    const dialog=page.getByRole('dialog');
    if (scenario === 'proxy-stopped') await expect(dialog.getByRole('button',{name:/强制接管/})).toBeDisabled();
    if (scenario === 'proxy-unknown') await expect(dialog).toContainText('系统代理状态待确认');
    await dialog.getByRole('button',{name:/清除系统代理/}).click();
    await expect(page.getByLabel('模式操作')).toHaveText('proxy-reset');
    await page.evaluate(()=>window.dispatchEvent(new Event('fixture-finish-reset')));
    if (scenario === 'proxy-reset-failure') {
      await expect(dialog.getByRole('alert')).toHaveText('系统拒绝修改代理设置');
      await expect(dialog.getByRole('button',{name:/清除系统代理/})).toBeEnabled();
      await expect(dialog).toContainText('127.0.0.1:7891');
    } else {
      await expect(dialog).toHaveCount(0);
      await expect(page.getByRole('button',{name:'开启代理',exact:true})).toBeEnabled();
    }
  });
}

test('professional live connection summary opens the existing connections page', async ({page}) => {
  await page.goto('/?panel=mode-overview');
  await expect(page.getByRole('button', {name:'打开实时连接'})).toHaveCount(0);
  await page.getByRole('button', {name:'专业视图',exact:true}).click();
  const link = page.getByRole('button', {name:'打开实时连接'});
  await expect(link.locator('..')).toContainText('4');
  await link.click();
  await expect(page.getByLabel('当前页面')).toHaveText('connections');
  await expect(page.getByLabel('模式操作')).toHaveText('');
});

test('Lite overview opens the dedicated Nodes page', async ({ page }) => {
  await page.goto('/?panel=mode-overview');
  const current = page.getByLabel('当前页面');
  await expect(current).not.toHaveText('nodes');
  await page.getByRole('button', { name: '打开节点页面' }).click();
  await expect(current).toHaveText('nodes');
});

test('a quiet traffic stream expires before the overview clock and resumes on a new sample', async ({ page }) => {
  await page.clock.install();
  await page.goto('/?panel=mode-overview');
  const rate = page.locator('.lite-live-up');
  const sample = () => page.evaluate(() => window.dispatchEvent(new CustomEvent('fixture-traffic-sample', {
    detail: { up: 128, down: 0, upRate: 193_000, downRate: 32_000 },
  })));
  await expect(rate).toBeVisible();
  await sample();
  await expect(rate).toContainText('193 KB/s');
  await page.clock.fastForward(10_100);
  await expect(page.locator('.lite-live-rates')).toHaveText(/—.*—/);
  await sample();
  await expect(rate).toContainText('193 KB/s');
});

test('stopped TUN with saved intent offers start and cancellation separately in both Pro and Lite', async ({page}, testInfo) => {
  await page.goto('/?panel=mode-overview&mode=desired');
  // Lite view: must show stopped TUN status + explicit re-enable and cancel-restore buttons
  await expect(page.getByRole('status', { name: '代理运行状态' })).toContainText('TUN 已停止');
  await expect(page.getByRole('button', { name: '重新开启 TUN' })).toBeEnabled();
  await expect(page.getByRole('button', { name: '取消自动恢复' })).toBeEnabled();
  await page.screenshot({ path: testInfo.outputPath('lite-tun-stopped.png') });

  await page.getByRole('button', { name: '专业视图' }).click();
  const card = page.getByRole('region', { name: 'TUN 与网络栈' });
  await expect(card.getByRole('switch')).not.toBeChecked();
  await expect(card).not.toContainText('不支持');
  await expect(card.getByRole('button', { name: '立即重试 TUN 网络恢复' })).toHaveCount(0);
  await expect(card.getByRole('button', { name: '重新开启 TUN' })).toBeEnabled();
  await page.screenshot({ path: testInfo.outputPath('tun-stopped.png') });
  await card.getByRole('button', { name: '查看 TUN 接管详情' }).click();
  const dialog = page.getByRole('dialog', { name: '网络检查' });
  await dialog.getByRole('button', { name: '重新开启 TUN' }).click();
  await expect(page.getByLabel('模式操作')).toHaveText('tun-enable');
  await expect(card.getByRole('switch')).toBeChecked();
  await page.reload();
  await page.getByRole('button', { name: '专业视图' }).click();
  await page.getByRole('button', { name: '取消自动恢复', exact:true }).click();
  await expect(page.getByLabel('模式操作')).toHaveText('tun-disable');
  await expect(card.getByRole('switch')).not.toBeChecked();
  await expect(card.getByRole('button', { name: '重新开启 TUN' })).toHaveCount(0);
});

test('Pro inspect dialog offers immediate TUN retry when TUN is running but unhealthy', async ({page}) => {
  await page.goto('/?panel=mode-overview&mode=failure');
  await page.getByRole('button', { name: '专业视图' }).click();
  const card = page.getByRole('region', { name: 'TUN 与网络栈' });
  await card.getByRole('button', { name: '查看 TUN 接管详情' }).click();
  const dialog = page.getByRole('dialog', { name: '网络检查' });
  const retry = dialog.getByRole('button', { name: '立即重试 TUN', exact: true });
  await expect(retry).toBeEnabled();
  await retry.click();
  await expect(page.getByLabel('模式操作')).toHaveText('tun-recover');
});

test('degraded reachable kernel keeps controls operable and exposes isolation and config-apply details in Lite and Pro', async ({page}) => {
  await page.goto('/?panel=mode-overview&mode=kernel-degraded');
  await expect(page.getByRole('status', { name: '代理运行状态' })).toContainText('内核转发受限');
  await expect(page.locator('.lite-capture-detail')).toContainText('内核转发');
  await expect(page.getByRole('radio', { name: '全局', exact: true })).toBeEnabled();

  await page.getByRole('button', { name: '专业视图', exact: true }).click();
  await expect(page.locator('.core-state-text')).toHaveText('转发受限');
  await expect(page.getByRole('region', { name: '需要处理' })).toContainText('系统代理已开启，但内核转发未就绪');
  await expect(page.getByRole('region', { name: '需要处理' })).not.toContainText('控制接口未就绪');
  const tunCard = page.getByRole('region', { name: 'TUN 与网络栈' });
  await expect(tunCard.getByRole('switch')).toBeChecked();
  await expect(tunCard.getByRole('switch')).toBeEnabled();

  await page.getByRole('region', { name: '需要处理' }).getByRole('button', { name: '查看原因' }).click();
  const dialog = page.getByRole('dialog', { name: '网络检查' });
  await expect(dialog).toContainText('控制接口可通信 · 转发未就绪');
  await expect(dialog).toContainText('已隔离组件 1 个');
  await expect(dialog).toContainText('已隔离入站 2 个');
  await expect(dialog).toContainText('旧资源清理中');
  await expect(dialog).toContainText('原运行状态未受影响');
});

test('unknown legacy ping-only kernel health never renders green healthy in Lite while staying operable in Lite and Pro', async ({page}) => {
  await page.goto('/?panel=mode-overview&mode=health-unknown');
  // Lite mode: capture is on, NOT green confirmed healthy, NOT red fault, controls operable
  await expect(page.locator('.lite-hero')).not.toHaveClass(/\bon\b/);
  await expect(page.locator('.lite-hero')).not.toHaveClass(/\bfailed\b/);
  await expect(page.locator('.lite-status-title')).toHaveText('代理已开启');
  await expect(page.locator('.lite-capture-badge')).not.toHaveClass(/\bhealthy\b/);
  await expect(page.locator('.lite-capture-badge')).toContainText('健康待确认');
  await expect(page.getByRole('radio', { name: '全局', exact: true })).toBeEnabled();

  // Pro mode: CoreStatusCard and Overview both reflect unconfirmed health while keeping TUN switch operable
  await page.getByRole('button', { name: '专业视图', exact: true }).click();
  await expect(page.locator('.core-state-text')).toHaveText('服务中 · 待确认');
  await expect(page.getByRole('region', { name: '需要处理' })).toContainText('内核健康状态待确认');
  const tunCard = page.getByRole('region', { name: 'TUN 与网络栈' });
  await expect(tunCard.getByRole('switch')).toBeChecked();
  await expect(tunCard.getByRole('switch')).toBeEnabled();
});

test('outbound peer metadata follows config generation and ignores late details and same-key polls', async ({ page }) => {
  await page.addInitScript(() => {
    for (const event of ['fixture-endpoint-catalog-read', 'fixture-peer-read']) {
      window.addEventListener(event, () => {
        sessionStorage.setItem(event, String(Number(sessionStorage.getItem(event)) + 1));
      });
    }
  });
  const reads = () => page.evaluate(() =>
    ['fixture-endpoint-catalog-read', 'fixture-peer-read'].map(key => Number(sessionStorage.getItem(key))));
  const snapshot = (generation: number, age: number) => page.evaluate(detail => {
    window.dispatchEvent(new CustomEvent('fixture-peer-snapshot', { detail }));
  }, { generation, age });

  await page.goto('/?panel=mode-overview&mode=peer-refresh');
  await page.getByRole('button', { name: '专业视图' }).click();
  const alert = page.getByRole('region', { name: '需要处理' });
  await expect(alert).toContainText('name1');
  await alert.getByRole('button', { name: '查看原因' }).click();
  const card = page.locator('.outbound-group-card[data-endpoint-tag="wg-a"]');
  await card.locator('.outbound-group-trigger').click();
  const row = card.locator('.outbound-peer-row');
  await expect(row).toContainText('10.0.0.1/32');
  await snapshot(1, 120000);
  await expect(row).toContainText('2 分钟前');
  expect(await reads()).toEqual([1, 1]);

  await page.evaluate(() => window.dispatchEvent(new Event('fixture-endpoint-hold-read')));
  await snapshot(2, 180000);
  await expect.poll(reads).toEqual([2, 1]);
  await expect(row).toContainText('Peer 1');
  await expect(row).not.toContainText('name1');
  await expect(row.locator('.outbound-ip-chip')).toHaveCount(0);
  await page.evaluate(() => window.dispatchEvent(new Event('fixture-endpoint-release-read')));
  await expect.poll(reads).toEqual([2, 2]);
  await snapshot(3, 240000);
  await expect(row).toContainText('10.0.0.3/32');
  await page.evaluate(() => window.dispatchEvent(new Event('fixture-release-peer')));
  await snapshot(3, 300000);
  await expect(row).toContainText('5 分钟前');
  await expect(row).toContainText('name3');
  await expect(row.locator('.outbound-ip-chip')).toHaveText('10.0.0.3/32');
  expect(await reads()).toEqual([3, 3]);
});
