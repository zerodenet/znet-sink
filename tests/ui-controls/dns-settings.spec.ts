import { test, expect, type Page } from '@playwright/test';

async function editClientDns(page: Page) {
  await page.getByRole('switch', { name: 'DNS 劫持', exact: true }).click();
}

test('DNS actions follow edits and retire after a confirmed apply in desktop settings', async ({ page }) => {
  await page.goto('/?panel=dns&shell&dns-endpoints&scope=proxy');
  await page.getByRole('navigation', { name: '设置' }).getByRole('button', { name: '域名解析' }).click();
  const mode = page.getByRole('radio', { name: 'Fake-IP', exact: true });
  const save = page.getByRole('button', { name: '保存并应用', exact: true });
  const discard = page.getByRole('button', { name: '放弃', exact: true });
  const capture = page.getByText('未开启', { exact: true });
  await expect(mode).toBeVisible();
  await expect(capture).toBeVisible();
  await expect(save).toHaveCount(0);
  await mode.click();
  await expect(save).toBeInViewport();
  await expect(capture).toBeVisible();
  await discard.click();
  await expect(mode).toHaveAttribute('aria-checked', 'false');
  await expect(save).toHaveCount(0);
  await mode.click();
  await save.press('Enter');
  const applied = page.getByRole('status').filter({ hasText: '已应用' });
  await expect(applied).toBeVisible();
  await expect(page.getByRole('button', { name: /已保存|保存并应用/ })).toHaveCount(0);
  await expect(applied).toHaveCount(0);
  await expect(capture).toBeVisible();
  await expect(mode).toHaveAttribute('aria-checked', 'true');
});

test('DNS creation and reset are explicit edits even without changing another field', async ({ page }) => {
  await page.goto('/?panel=dns&scope=proxy');
  const create = page.getByRole('button', { name: '创建覆盖' });
  await create.click();
  await expect(page.getByRole('button', { name: '保存并应用' })).toBeEnabled();
  await page.getByRole('button', { name: '放弃', exact: true }).click();
  await expect(create).toBeVisible();
  await page.getByRole('button', { name: '编辑客户端 DNS' }).click();
  await page.getByRole('button', { name: '恢复自动默认' }).click();
  await page.getByRole('button', { name: '恢复默认', exact: true }).click();
  await expect(page.getByLabel('保存结果')).toContainText('"dnsCustomized":false');
  const pending = page.getByRole('status').filter({ hasText: '已保存，待内核确认' });
  await expect(pending).toBeVisible();
  await editClientDns(page);
  await page.getByRole('button', { name: '放弃', exact: true }).click();
  await expect(pending).toBeVisible();
  await expect(page.getByRole('button', { name: /已保存|保存并应用/ })).toHaveCount(0);
});

test('WireGuard DNS detour is editable and persists as a global client DNS edit', async ({ page }) => {
  await page.goto('/?panel=dns', { waitUntil: 'domcontentloaded' });
  const save = page.getByRole('button', { name: '保存并应用', exact: true });
  await expect(page.getByRole('button', { name: '编辑 wg-a-dns', exact: true })).toBeVisible();
  await expect(save).toHaveCount(0);
  await expect(page.getByText('出站 wg-a 已不存在', { exact: false })).toHaveCount(0);
  await page.getByRole('button', { name: '编辑 wg-a-dns', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'DNS 上游经由出站' }).click();
  await expect(page.getByRole('option', { name: '出站 · wg-a (wireguard)', exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: '出站 · node-a (socks5)', exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: '策略组 · Proxy', exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: 'wg-a（已失效）', exact: true })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await dialog.getByRole('spinbutton', { name: '端口', exact: true }).fill('5353');
  await dialog.getByRole('button', { name: '保存修改', exact: true }).click();
  await expect(save).toBeEnabled();
  await save.click();
  const saved = page.getByLabel('保存结果');
  await expect(saved).toContainText('"dns"');
  const result = JSON.parse((await saved.textContent())!);
  expect(result.dns.servers['wg-a-dns']).toMatchObject({ detour: 'wg-a', port: 5353 });
  expect(result.dns.dispatch[0].server).toBe('wg-a-dns');
  expect(result.dnsCustomized).toBe(true);
  expect(result.systemProxy).toEqual({ tun: { dnsHijack: false } });
  expect(Object.keys(result).sort()).toEqual(['dns', 'dnsCustomized', 'systemProxy']);
});

test('missing concrete detours still block save', async ({ page }) => {
  await page.goto('/?panel=dns&mode=missing-target', { waitUntil: 'domcontentloaded' });
  await editClientDns(page);
  await expect(page.getByText('servers.wg-a-dns.detour：出站 wg-a 已不存在或未进入活动配置')).toBeVisible();
  await expect(page.getByRole('button', { name: '保存并应用', exact: true })).toBeDisabled();
});

test('unavailable target inventory does not misreport an existing detour as deleted', async ({ page }) => {
  await page.goto('/?panel=dns&mode=target-read-failure', { waitUntil: 'domcontentloaded' });
  await editClientDns(page);
  await expect(page.getByRole('button', { name: '保存并应用', exact: true })).toBeEnabled();
  await expect(page.getByText('出站 wg-a 已不存在', { exact: false })).toHaveCount(0);
});

test('unavailable rule inventory reports an unknown reference instead of a deleted rule', async ({ page }) => {
  await page.goto('/?panel=dns&mode=rule-read-failure', { waitUntil: 'domcontentloaded' });
  await editClientDns(page);
  await expect(page.getByText('规则集引用暂未确认：Rule inventory unavailable')).toBeVisible();
  await expect(page.getByText('以下 DNS 分流规则集已失效：', { exact: false })).toHaveCount(0);
  await expect(page.getByRole('button', { name: '保存并应用', exact: true })).toBeEnabled();
  await page.getByRole('button', { name: '重试', exact: true }).click();
  await expect(page.getByText('以下 DNS 分流规则集已失效：', { exact: false })).toHaveCount(0);
});

test('confirmed missing rules still block applying DNS configuration', async ({ page }) => {
  await page.goto('/?panel=dns&mode=rule-missing', { waitUntil: 'domcontentloaded' });
  await editClientDns(page);
  await expect(page.getByText('以下 DNS 分流规则集已失效：dler-domestic。')).toBeVisible();
  await expect(page.getByRole('button', { name: '保存并应用', exact: true })).toBeDisabled();
});

test('mobile DNS rule management keeps the host navigation stack and dirty draft guard', async ({page})=>{
  await page.setViewportSize({width:320,height:740});
  await page.goto('/mobile.html?panel=dns&mode=rule-read-failure');
  await page.getByRole('navigation',{name:'主导航'}).getByRole('button',{name:'更多',exact:true}).click();
  await page.getByRole('button',{name:'设置',exact:true}).click();
  await page.getByRole('button',{name:'DNS',exact:true}).click();
  await expect(page.getByText('规则集引用暂未确认：Rule inventory unavailable')).toBeVisible();
  await page.getByRole('radio',{name:'Fake-IP',exact:true}).click();
  await page.getByRole('button',{name:'管理规则集',exact:true}).click();
  const confirmation=page.getByRole('dialog',{name:'放弃未保存的设置？',exact:true});
  await expect(confirmation).toBeVisible();
  await confirmation.getByRole('button',{name:'继续编辑',exact:true}).click();
  await expect(confirmation).toHaveCount(0);
  await expect(page.locator('.secondary-pane:not(.inactive) .secondary-header h1')).toHaveText('DNS');
  await expect(page.getByRole('radio',{name:'Fake-IP',exact:true})).toHaveAttribute('aria-checked','true');
  await page.getByRole('button',{name:'管理规则集',exact:true}).click();
  await confirmation.getByRole('button',{name:'放弃修改',exact:true}).click();
  await expect(confirmation).toHaveCount(0);
  await expect(page.locator('.secondary-pane:not(.inactive) .secondary-header h1')).toHaveText('路由与规则集');
  await page.getByRole('button',{name:'返回',exact:true}).click();
  await expect(page.locator('.secondary-pane:not(.inactive) .secondary-header h1')).toHaveText('DNS');
  await expect(page.getByRole('radio',{name:'Fake-IP',exact:true})).toHaveAttribute('aria-checked','false');
  await expect(page.getByRole('button',{name:'编辑 wg-a-dns',exact:true})).toBeVisible();
  await expect(page.getByRole('navigation',{name:'主导航'}).getByRole('button')).toHaveCount(4);
});

test('DNS dispatch can select client-managed and subscription rule sets and save their stable tags', async ({ page }) => {
  await page.goto('/?panel=dns&mode=client-dns-rules', { waitUntil: 'domcontentloaded' });
  await page.getByRole('button', { name: '新增 DNS 分流', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'DNS 分流条件类型' }).click();
  await page.getByRole('option', { name: '规则集', exact: true }).click();
  await dialog.getByRole('button', { name: 'DNS 分流规则集' }).click();
  await expect(page.getByRole('option', { name: '订阅媒体 · 远端 · subscription-media', exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: '办公域名 · 本地 · gui-common-office', exact: true })).toBeVisible();
  await page.getByRole('option', { name: '中国大陆域名 · 内置 · gui-common-domestic', exact: true }).click();
  await expect(dialog.getByText('DNS 引用不依赖公共路由规则开关。', { exact: false })).toBeVisible();
  await expect(dialog.getByRole('button', { name: '管理规则集', exact: true })).toBeVisible();
  await dialog.getByRole('button', { name: '添加分流', exact: true }).click();
  await page.getByRole('button', { name: '保存并应用', exact: true }).click();
  await expect(page.getByLabel('保存结果')).toContainText('gui-common-domestic');
  const saved = JSON.parse((await page.getByLabel('保存结果').textContent())!);
  expect(saved.dns.dispatch[1].condition).toEqual({ type: 'rule_set', tag: 'gui-common-domestic' });
  expect(saved.dnsCustomized).toBe(true);
  expect(Object.keys(saved).sort()).toEqual(['dns', 'dnsCustomized', 'systemProxy']);
});

for (const extra of ['', '&failed-groups', '&mode=target-read-failure']) {
  test('local DNS endpoints are selectable before the long proxy list ' + (extra || 'with all sources'), async ({ page }) => {
    await page.goto('/?panel=dns&dns-endpoints' + extra);
    await page.getByRole('group', { name: 'DNS 配置作用域' }).getByRole('button', { name: /客户端 DNS/ }).click();
    await page.getByRole('button', {name:'编辑 wg-a-dns', exact:true}).click();
    const dialog = page.getByRole('dialog');
    const trigger = dialog.getByRole('button', {name:'DNS 上游经由出站'});
    await trigger.click();
    const endpoint = page.getByRole('option', {name:'端点 · Starters',exact:true});
    await expect(endpoint).toBeInViewport();
    await expect(page.getByRole('option', {name:/Starters/})).toHaveCount(1);
    await expect(page.getByRole('option', {name:/Listen-only/})).toHaveCount(0);
    await endpoint.click();
    await expect(trigger).toContainText('端点 · Starters');
    await dialog.getByRole('button', {name:'保存修改', exact:true}).click();
    await expect(page.getByTestId('dns-source-policy-bar')).toContainText('dog-sub');
    await page.getByRole('button', {name:'保存并应用',exact:true}).click();
    const saved = page.getByLabel('保存结果');
    await expect(saved).toContainText('"detour":"Starters"');
    expect(JSON.parse((await saved.textContent())!).dns.servers['wg-a-dns']).toMatchObject({host:'192.168.1.180',port:53,detour:'Starters'});
  });
}

test('C4 DNS capability limitations are collapsed as notes, include Chinese fallbacks, and never block UDP/DoH save', async ({ page }) => {
  await page.goto('/?panel=dns&dns-endpoints&dns-limitations', { waitUntil: 'domcontentloaded' });
  await page.getByRole('group', { name: 'DNS 配置作用域' }).getByRole('button', { name: /客户端 DNS/ }).click();
  await page.getByRole('button', { name: /高级选项/ }).click();
  const notes = page.getByTestId('dns-capability-notes');
  await expect(notes).toBeVisible();
  await expect(notes).not.toHaveAttribute('open', '');
  await expect(notes).toContainText('内核能力边界说明（5 项）');

  // Ordinary UDP split dispatch stays savable even with all 4 limitations + unknown code present
  await editClientDns(page);
  const save = page.getByRole('button', { name: '保存并应用', exact: true });
  await expect(save).toBeEnabled();

  // Expanding reveals categorized Chinese descriptions, suggestions, and raw codes
  await notes.locator('summary').click();
  await expect(notes).toHaveAttribute('open', '');
  await expect(notes).toContainText('DoQ 上游暂不支持指定出口');
  await expect(notes).toContainText('系统解析器由操作系统选择出口');
  await expect(notes).toContainText('ECH 握手内层主机名不可还原');
  await expect(notes).toContainText('应用自带加密 DNS 可能绕过本机劫持');
  await expect(notes).toContainText('内核声明的附加 DNS 能力边界');
  await expect(notes).toContainText('dns_future_unknown_code');
  await expect(notes.getByRole('button', { name: '复制诊断码', exact: true })).toBeVisible();

  // Toggling DNS hijack reveals contextual takeover note
  await expect(page.getByText(/浏览器或应用自带加密 DNS 会绕过本机 53 端口劫持/)).toBeVisible();

  // Contextual hints inside server dialog for system and DoQ
  await page.getByRole('button', { name: '添加', exact: true }).first().click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'DNS 服务器协议' }).click();
  await page.getByRole('option', { name: 'system', exact: true }).click();
  await expect(dialog).toContainText('系统解析器由操作系统选择出口');
  await dialog.getByRole('button', { name: 'DNS 服务器协议' }).click();
  await page.getByRole('option', { name: 'DoQ', exact: true }).click();
  await expect(dialog).toContainText('当前内核不支持 DoQ 经指定出口转发');
  await dialog.getByRole('button', { name: '取消', exact: true }).click();
});

test('C3 proxy-scoped DNS editing, dry-run/live query, safe server removal, and protocol switch prompt', async ({ page }) => {
  // 1. Open in proxy scope for dog-sub (which has its own alidns)
  await page.goto('/?panel=dns&dns-endpoints&scope=proxy', { waitUntil: 'domcontentloaded' });
  const scopeGroup = page.getByRole('group', { name: 'DNS 配置作用域' });
  await expect(scopeGroup.getByRole('button', { name: /dog-sub/ })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByText('接管系统 DNS')).toBeVisible();
  await expect(page.getByTestId('dns-source-policy-bar').getByRole('radio', { name: '客户端', exact: true })).toBeVisible();

  // Add internal server office -> 192.168.1.180:53 via Starters
  await page.getByRole('button', { name: '添加', exact: true }).first().click();
  const serverDialog = page.getByRole('dialog');
  await serverDialog.getByLabel('服务器名称', { exact: true }).fill('office');
  await serverDialog.getByLabel('Host', { exact: true }).fill('192.168.1.180');
  await serverDialog.getByRole('button', { name: 'DNS 上游经由出站' }).click();
  await page.getByRole('option', { name: '端点 · Starters', exact: true }).click();

  // Protocol switch to DoQ with detour prompts before dropping detour; keeping keeps detour intact
  await serverDialog.getByRole('button', { name: 'DNS 服务器协议' }).click();
  await page.getByRole('option', { name: 'DoQ', exact: true }).click();
  await expect(serverDialog.getByTestId('dns-type-switch-confirm')).toBeVisible();
  await serverDialog.getByRole('button', { name: '保持原协议', exact: true }).click();
  await expect(serverDialog.getByTestId('dns-type-switch-confirm')).toHaveCount(0);
  await serverDialog.getByRole('button', { name: '添加服务器', exact: true }).click();

  // Add split dispatch rule: corp.internal -> office
  await page.getByRole('button', { name: '新增 DNS 分流', exact: true }).click();
  const dispatchDialog = page.getByRole('dialog');
  await dispatchDialog.locator('textarea').fill('corp.internal');
  await dispatchDialog.getByRole('button', { name: '分流 DNS 服务器' }).click();
  await page.getByRole('option', { name: 'office', exact: true }).click();
  await dispatchDialog.getByRole('button', { name: '添加分流', exact: true }).click();

  // Dry-run test inside test dialog: internal domain hits office via Starters; external hits alidns direct
  await page.getByRole('button', { name: '测试域名', exact: true }).click();
  const tester = page.getByTestId('dns-query-tester');
  await tester.getByLabel('试算或查询域名').fill('git.corp.internal');
  await tester.getByRole('button', { name: '本地试算', exact: true }).click();
  await expect(tester.getByTestId('dns-dry-run-result')).toContainText('草稿试算');
  await expect(tester.getByTestId('dns-dry-run-result')).toContainText('office');
  await expect(tester.getByTestId('dns-dry-run-result')).toContainText('经由 Starters');

  await tester.getByLabel('试算或查询域名').fill('www.baidu.com');
  await tester.getByRole('button', { name: '本地试算', exact: true }).click();
  await expect(tester.getByTestId('dns-dry-run-result')).toContainText('alidns');
  await expect(tester.getByTestId('dns-dry-run-result')).toContainText('直接连接');
  await page.getByRole('dialog').getByRole('button', { name: '关闭', exact: true }).first().click();

  // Safe server removal: shows references, cancel keeps original draft intact
  await page.getByRole('button', { name: '删除 office', exact: true }).click();
  const removeDialog = page.getByRole('dialog', { name: '删除 DNS 服务器「office」？' });
  await expect(removeDialog).toBeVisible();
  await expect(removeDialog).toContainText('分流规则 #1');
  await removeDialog.getByRole('button', { name: '取消', exact: true }).click();
  await expect(page.getByRole('button', { name: '删除 office', exact: true })).toBeVisible();

  // Adding a detoured server automatically expands Advanced Options and requires a direct node_server
  await expect(page.getByText(/存在通过出站转发的 DNS 上游，必须选择一个直连的节点解析服务器/)).toBeVisible();
  await page.getByRole('button', { name: '节点解析服务器' }).click();
  await page.getByRole('option', { name: 'alidns', exact: true }).click();

  // Save proxy DNS (must write proxyDnsSave with expectedRevision and NOT global tun hijack)
  await page.getByRole('button', { name: '保存并应用', exact: true }).click();
  const saved = page.getByLabel('保存结果');
  await expect(saved).toContainText('"proxyDnsSave"');
  const payload = JSON.parse((await saved.textContent())!);
  expect(payload.proxyDnsSave.configId).toBe('main');
  expect(payload.proxyDnsSave.expectedRevision).toBe(1);
  expect(payload.proxyDnsSave.dns.servers.office).toMatchObject({ host: '192.168.1.180', port: 53, detour: 'Starters' });
  expect(payload.systemProxy).toBeUndefined();
});

test('Hosts subtab mounts system hosts, validates wildcards, and saves merged overrides', async ({ page }) => {
  await page.goto('/?panel=dns', { waitUntil: 'domcontentloaded' });
  await page.getByTestId('dns-panel-subtab').getByRole('radio', { name: 'Hosts', exact: true }).click();
  await expect(page.getByTestId('hosts-settings-section')).toBeVisible();

  // Mount OS system hosts file in one click
  await page.getByTestId('hosts-mount-system-btn').click();
  await expect(page.getByTestId('hosts-mounted-files-section')).toContainText('系统 Hosts');
  await expect(page.getByTestId('hosts-mount-system-btn')).toBeDisabled();

  // Add a manual wildcard override & reject malformed wildcard first
  await page.getByTestId('hosts-add-entry-btn').click();
  await page.getByTestId('hosts-entry-pattern-input').fill('bad.*.internal');
  await page.getByTestId('hosts-entry-addresses-input').fill('10.0.0.5');
  await page.getByTestId('hosts-entry-confirm-btn').click();
  await expect(page.getByRole('alert')).toContainText('通配符');

  await page.getByTestId('hosts-entry-pattern-input').fill('*.Corp.Internal.');
  await page.getByTestId('hosts-entry-addresses-input').fill('10.0.0.5, fd00::5');
  await page.getByTestId('hosts-entry-confirm-btn').click();

  // Save and verify effective preview shows both mounted file and wildcard manual override
  await page.getByTestId('hosts-save-button').click();
  const preview = page.getByTestId('hosts-effective-preview-section');
  await expect(preview).toContainText('*.corp.internal');
  await expect(preview).toContainText('10.0.0.5, fd00::5');
  await expect(preview).toContainText('sys.internal');
  await expect(preview).toContainText('手动覆盖');
  await expect(preview).toContainText('挂载 · 系统 Hosts');
});

test('DNS source policy bar switches persistent preference and surfaces effective source in modal', async ({ page }) => {
  await page.goto('/?panel=dns&dns-endpoints&dns-customized', { waitUntil: 'domcontentloaded' });
  const bar = page.getByTestId('dns-source-policy-bar');
  await expect(bar).toBeVisible();
  await expect(bar).toContainText('客户端 DNS');

  await bar.getByRole('radio', { name: '订阅', exact: true }).click();
  const saved = page.getByLabel('保存结果');
  await expect(saved).toContainText('"proxyDnsPreference"');
  expect(JSON.parse((await saved.textContent())!).proxyDnsPreference).toMatchObject({
    configId: 'main',
    preference: 'use-profile',
  });
  await expect(bar).toContainText('dog-sub');

  await page.getByRole('button', { name: '生效配置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '生效配置' });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('DNS：订阅 DNS');
});

test('sealed managed profile with DNS shows sealed banner and still allows toggling DNS source policy', async ({ page }) => {
  await page.goto('/?panel=dns&dns-sealed&scope=proxy', { waitUntil: 'domcontentloaded' });
  await expect(page.getByTestId('proxy-dns-sealed-banner')).toBeVisible();
  const bar = page.getByTestId('dns-source-policy-bar');
  await bar.getByRole('radio', { name: '客户端', exact: true }).click();
  const saved = page.getByLabel('保存结果');
  await expect(saved).toContainText('"preference":"use-client"');
  await expect(bar).toContainText('客户端 DNS');
});

test('DNS panel avoids horizontal overflow and topbar squeezing at default 900x650 desktop width and 390px mobile width', async ({ page }) => {
  // Default desktop window (900x650) with SectionWorkspace nav (~672px panel width) + long profile name
  await page.setViewportSize({ width: 900, height: 650 });
  await page.goto('/?panel=dns&dns-showcase&dns-customized&dns-long-name', { waitUntil: 'domcontentloaded' });
  await expect(page.getByRole('switch', { name: 'DNS 劫持' })).toBeVisible();
  await editClientDns(page);
  await expect(page.getByRole('button', { name: '保存并应用', exact: true })).toBeEnabled();
  await page.addStyleTag({ content: '.dns-shell { max-width: 672px !important; }' });

  const desktopMetrics = await page.evaluate(() => {
    const shell = document.querySelector('.dns-shell') as HTMLElement;
    const topbar = document.querySelector('.dns-topbar') as HTMLElement;
    const sourceRow = document.querySelector('[data-testid="dns-source-policy-bar"]') as HTMLElement;
    const scopeName = document.querySelector('.scope-chip-name') as HTMLElement;
    return {
      overflowX: shell.scrollWidth - shell.clientWidth,
      topbarHeight: topbar.getBoundingClientRect().height,
      sourceRowHeight: sourceRow.getBoundingClientRect().height,
      scopeNameWidth: scopeName.getBoundingClientRect().width,
    };
  });
  expect(desktopMetrics.overflowX).toBeLessThanOrEqual(1);
  expect(desktopMetrics.topbarHeight).toBeLessThanOrEqual(46);
  expect(desktopMetrics.sourceRowHeight).toBeLessThanOrEqual(44);
  expect(desktopMetrics.scopeNameWidth).toBeLessThanOrEqual(136);

  // Mobile width (390x844): rows wrap cleanly without horizontal overflow
  await page.setViewportSize({ width: 390, height: 844 });
  const mobileOverflow = await page.evaluate(() => {
    const shell = document.querySelector('.dns-shell') as HTMLElement;
    return shell.scrollWidth - shell.clientWidth;
  });
  expect(mobileOverflow).toBeLessThanOrEqual(1);
});
