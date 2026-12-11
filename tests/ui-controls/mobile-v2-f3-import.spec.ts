import { expect, test, type Page } from '@playwright/test';
import { content1024, installHost, type HostSettings } from './mobile-v2-f3-host';

const source = 'https://fixture.example.invalid/1024';
const addSheet = (page: Page) => page.locator('[data-profile-add-sheet]');
const importSubscription = (page: Page) => addSheet(page).getByRole('button', { name: '导入订阅', exact: true });
const activeCard = (page: Page, name: string) => page.getByRole('region', { name: `当前配置 ${name}`, exact: true });
const inactiveCard = (page: Page, name: string) => page.getByRole('button', { name: `切换并展开配置：${name}`, exact: true });
const calls = (page: Page, command: string) => page.evaluate((cmd) =>
  window.f3Host.calls.filter((call) => call.command === cmd).map((call) => call.input), command);
const publications = (page: Page) => page.evaluate(() => window.f3Host.publications);

async function open(page: Page, settings: Omit<HostSettings, 'content'>, home = false) {
  await page.route('**/*', (route) => new URL(route.request().url()).hostname === '127.0.0.1'
    ? route.continue() : route.abort());
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(installHost, { ...settings, content: content1024() });
  await page.goto(home ? '/mobile-v2-f3.html?home' : '/mobile-v2-f3.html');
  await page.waitForFunction(() => window.f3View?.ready());
}

test('DNS failure offers repair before unrelated refresh settles', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  await open(page, { profiles: 1, connectFailure: 'dns' }, true);
  await hold(page, 'gui_connection_status');
  await page.getByRole('button', { name: '开启代理连接', exact: true }).click();
  await expect(page.getByText('连接失败', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: '修复 DNS', exact: true }).click();
  await expect.poll(() => calls(page, 'gui_dns_edit_snapshot').then(items => items.length)).toBeGreaterThan(0);
  expect(await calls(page, 'gui_connect')).toHaveLength(1);
  await release(page, 'gui_connection_status');
  expect(errors).toEqual([]);
});

test('unconfirmed native retirement offers readback, not a second start', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  await open(page, { profiles: 1, connectFailure: 'fenced' }, true);
  await page.getByRole('button', { name: '开启代理连接', exact: true }).click();
  const readback = page.getByRole('button', { name: '刷新核对', exact: true });
  await expect(readback).toBeVisible();
  const previousReads = (await calls(page, 'gui_mobile_platform_snapshot')).length;
  await readback.click();
  expect(errors).toEqual([]);
  await expect.poll(() => calls(page, 'gui_mobile_platform_snapshot').then(items => items.length)).toBeGreaterThan(previousReads);
  expect(await calls(page, 'gui_connect')).toHaveLength(1);
  expect(await calls(page, 'gui_tun_enable')).toHaveLength(0);
});

test('idle Android shell re-reads VPN permission on focus without starting capture', async ({ page }) => {
  await open(page, { profiles: 1 }, true);
  await expect.poll(() => page.evaluate(() => window.f3View.vpnState())).toBe('not-authorized');
  await page.evaluate(() => {
    window.f3Host.grantVpn();
    window.dispatchEvent(new Event('focus'));
  });
  await expect.poll(() => page.evaluate(() => window.f3View.vpnState())).toBe('off');
  expect(await calls(page, 'gui_connect')).toHaveLength(0);
  expect(await calls(page, 'gui_tun_enable')).toHaveLength(0);
});

test('Rule mode control while kernel is unavailable does not throw or write', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  await open(page, { profiles: 1 }, true);
  await page.getByRole('radio', { name: '规则', exact: true }).click();
  expect(await calls(page, 'gui_set_proxy_mode')).toHaveLength(0);
  expect(errors).toEqual([]);
});

test('unknown activation blocks a second download and a second activation from the same sheet', async ({ page }) => {
  await open(page, { profiles: 1, unknownActivation: true });
  await fillRemote(page, 'Unknown activation');
  await submit(page);
  await expect(addSheet(page).getByText(/夹具丢失激活回执/)).toBeVisible();
  await submit(page);
  await expect(addSheet(page).getByText(/没有重新下载或应用/)).toBeVisible();
  expect(await calls(page, 'proxy_config_add_subscription')).toHaveLength(1);
  expect(await calls(page, 'proxy_config_sync_subscription')).toHaveLength(0);
  expect(await calls(page, 'proxy_config_set_active')).toHaveLength(1);
  expect(await page.evaluate(() => window.f3View.current())).toBe('seed-0');
});

async function openAdd(page: Page) {
  // Both empty-state and toolbar buttons are real NodesView entry points.
  await page.getByRole('button', { name: '添加配置', exact: true }).first().click();
  await expect(addSheet(page)).toBeVisible();
}

async function fillRemote(page: Page, name: string) {
  await openAdd(page);
  await page.locator('#profile-add-remote-source').fill(source);
  await page.locator('#profile-add-remote-name').fill(name);
  await expect(importSubscription(page)).toBeEnabled();
}

const submit = (page: Page) => importSubscription(page).click();
const hold = (page: Page, command: string) => page.evaluate((cmd) => window.f3Host.hold(cmd), command);
const release = (page: Page, command: string) => page.evaluate((cmd) => window.f3Host.release(cmd), command);

async function assertPublishedOnce(page: Page, id: string, active: boolean) {
  await expect(addSheet(page)).toHaveCount(0);
  await expect(page.getByText('配置添加成功', { exact: true })).toHaveCount(1);
  expect(await publications(page)).toEqual([{ id, active, outbounds: 1026 }]);
  expect(await page.evaluate((id) => window.f3View.cardCount(id), id)).toBe(1);
  const captureCommands = await page.evaluate(() => window.f3Host.calls.filter(({ command }) =>
    ['gui_connect', 'gui_tun_enable', 'enable_system_proxy', 'gui_system_proxy_enable'].includes(command)));
  expect(captureCommands).toEqual([]);
}

test('connected import publishes one inactive card; advanced options reach the host and full content remains exportable', async ({ page }, info) => {
  await open(page, { profiles: 3, connected: true });
  await fillRemote(page, 'V2 kept');
  const sheet = addSheet(page);
  await sheet.getByRole('button', { name: /自动更新/ }).click();
  await sheet.getByRole('button', { name: '每 24 小时', exact: true }).click();
  await sheet.getByRole('button', { name: /高级选项/ }).click();
  await sheet.getByRole('button', { name: /User-Agent/ }).click();
  await sheet.getByRole('button', { name: /Clash Meta/ }).click();
  await sheet.getByLabel('节点过滤', { exact: true }).fill('fixture,!expired');
  await sheet.getByLabel('官网', { exact: true }).fill('https://fixture.example.invalid/site');
  await sheet.getByLabel('解密密码', { exact: true }).fill('fixture-only');
  for (const label of ['更新后重新加载', '更新后测延迟', '发送设备标识', '获取网站图标', '保留订阅自带分流规则', '优先使用配置自带 DNS']) {
    await sheet.getByRole('switch', { name: label, exact: true }).click();
  }
  const before = await page.evaluate(() => window.f3Host.calls.length);
  await hold(page, 'proxy_config_add_subscription');
  await importSubscription(page).dblclick();
  await expect.poll(async () => (await calls(page, 'proxy_config_add_subscription')).length).toBe(1);
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole('button', { name: /正在加载规则集/ })).toBeDisabled();
  await expect(inactiveCard(page, 'V2 kept')).toHaveCount(0);
  expect(await publications(page)).toEqual([]);
  await release(page, 'proxy_config_add_subscription');
  await assertPublishedOnce(page, 'p-sub-1', false);
  await expect(activeCard(page, 'Seed 0')).toBeVisible();
  expect(await page.evaluate(() => window.f3View.nodes()[0])).toBe('seed-0-fixture-0000');
  await expect(inactiveCard(page, 'V2 kept')).toContainText('1024 个节点');
  expect(await calls(page, 'proxy_config_set_active')).toEqual([]);
  expect(await calls(page, 'proxy_config_add_subscription')).toEqual([{
    name: 'V2 kept', url: source, enabled: true, updateIntervalSecs: 86400,
    userAgent: 'Clash.Meta', nodeFilter: 'fixture,!expired', websiteUrl: 'https://fixture.example.invalid/site',
    testPasswordMatched: true, reloadAfterUpdate: false, probeAfterUpdate: true, sendDeviceId: true,
    preserveRules: false, preferProfileDns: true, fetchSiteIcon: true, activate: false, useProxy: false,
  }]);
  const importCommands = await page.evaluate((start) => window.f3Host.calls.slice(start).map((call) => call.command), before);
  const counts = Map.groupBy(importCommands, (command) => command);
  await info.attach('submit-command-counts', {
    contentType: 'application/json', body: JSON.stringify(Object.fromEntries([...counts].map(([k, v]) => [k, v.length]))),
  });

  await page.getByRole('button', { name: '更多操作：V2 kept', exact: true }).click();
  await page.getByRole('button', { name: '导出', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.f3Host.exportSizes)).toEqual([1026]);
  expect(await calls(page, 'proxy_config_get')).toEqual([{ id: 'p-sub-1' }]);

  await page.getByRole('button', { name: '更多操作：V2 kept', exact: true }).click();
  await page.getByRole('button', { name: '编辑名称或链接', exact: true }).click();
  await page.getByRole('button', { name: /高级选项/ }).click();
  await expect(page.getByLabel('节点过滤', { exact: true })).toHaveValue('fixture,!expired');
  await expect(page.getByLabel('官网', { exact: true })).toHaveValue('https://fixture.example.invalid/site');
  await expect(page.getByRole('switch', { name: '更新后重新加载', exact: true })).toHaveAttribute('aria-checked', 'false');
  await expect(page.getByRole('switch', { name: '优先使用配置自带 DNS', exact: true })).toHaveAttribute('aria-checked', 'true');
});

test('rejected activation is not import success and keeps the old selection and retry identity', async ({ page }) => {
  await open(page, { profiles: 3, failActivation: true });
  await fillRemote(page, 'V2 activation rejected');
  await submit(page);
  await expect(addSheet(page).getByRole('alert')).toContainText('夹具拒绝激活');
  await expect(page.getByText('配置添加成功', { exact: true })).toHaveCount(0);
  expect(await page.evaluate(() => window.f3View.current())).toBe('seed-0');
  expect(await publications(page)).toEqual([{ id: 'p-sub-1', active: false, outbounds: 1026 }]);
  await expect(page.locator('#profile-add-remote-name')).toHaveValue('V2 activation rejected');
  await submit(page);
  await expect(addSheet(page)).toHaveCount(0);
  await expect(page.getByText('配置添加成功', { exact: true })).toHaveCount(1);
  await expect(activeCard(page, 'V2 activation rejected')).toContainText('1024 个节点');
  expect(await calls(page, 'proxy_config_add_subscription')).toHaveLength(1);
  expect((await calls(page, 'proxy_config_update')).map(input => input.id)).toEqual(['p-sub-1']);
  expect(await page.evaluate(() => window.f3View.cardCount('p-sub-1'))).toBe(1);
});

for (const profiles of [0, 3]) {
  test(`disconnected import (${profiles} existing configs) waits for activation receipt before success`, async ({ page }) => {
    await open(page, { profiles });
    await fillRemote(page, 'V2 activate');
    await hold(page, 'proxy_config_set_active');
    await submit(page);
    await expect.poll(() => calls(page, 'proxy_config_set_active')).toEqual([{ id: 'p-sub-1' }]);
    await expect(addSheet(page)).toBeVisible();
    await expect(activeCard(page, 'V2 activate')).toHaveCount(0);
    await expect(page.getByText('配置添加成功', { exact: true })).toHaveCount(0);
    expect(await publications(page)).toEqual([{ id: 'p-sub-1', active: false, outbounds: 1026 }]);
    await release(page, 'proxy_config_set_active');
    await assertPublishedOnce(page, 'p-sub-1', false);
    await expect(activeCard(page, 'V2 activate')).toContainText('1024 个节点');
    await expect.poll(() => page.evaluate(() => window.f3View.nodes().length)).toBe(1024);
  });
}

test('first sync failure keeps draft and retry publishes exactly once using the original id', async ({ page }) => {
  await open(page, { profiles: 3, connected: true, failSync: true });
  await fillRemote(page, 'V2 retry');
  await addSheet(page).getByRole('button', { name: /自动更新/ }).click();
  await addSheet(page).getByRole('button', { name: '每 6 小时', exact: true }).click();
  await submit(page);
  await expect(addSheet(page).getByRole('alert')).toContainText('夹具拒绝首次拉取');
  await expect(page.locator('#profile-add-remote-source')).toHaveValue(source);
  await expect(page.locator('#profile-add-remote-name')).toHaveValue('V2 retry');
  await expect(page.getByText('配置添加成功', { exact: true })).toHaveCount(0);
  expect(await publications(page)).toEqual([]);

  await submit(page);
  await assertPublishedOnce(page, 'p-sub-1', false);
  await expect(inactiveCard(page, 'V2 retry')).toContainText('1024 个节点');
  const adds = await calls(page, 'proxy_config_add_subscription');
  expect(adds).toHaveLength(1);
  expect(adds[0]).toMatchObject({ name: 'V2 retry', url: source, updateIntervalSecs: 21600 });
  const updates = await calls(page, 'proxy_config_update');
  expect(updates).toHaveLength(1);
  expect(updates[0]).toMatchObject({ id: 'p-sub-1', subscription: { url: source, updateIntervalSecs: 21600 } });
  const syncs = await calls(page, 'proxy_config_sync_subscription');
  expect(syncs).toEqual([{ id: 'p-sub-1', requestId: expect.stringMatching(/^[a-f0-9]{32}$/) }]);
  expect(await calls(page, 'subscription_sync')).toEqual([]);
});

test('connected import overlapping an admitted switch neither overrides the selection nor admits a second switch', async ({ page }) => {
  await open(page, { profiles: 3, connected: true });
  await fillRemote(page, 'V2 concurrent');
  await hold(page, 'proxy_config_add_subscription');
  await submit(page);
  await expect.poll(async () => (await calls(page, 'proxy_config_add_subscription')).length).toBe(1);
  await hold(page, 'proxy_config_set_active');
  await page.evaluate(() => { void window.f3View.select('seed-1'); });
  await expect.poll(() => calls(page, 'proxy_config_set_active')).toEqual([{ id: 'seed-1' }]);
  await page.evaluate(() => window.f3View.select('seed-2'));
  expect(await calls(page, 'proxy_config_set_active')).toEqual([{ id: 'seed-1' }]);
  await release(page, 'proxy_config_add_subscription');
  // selectProfile owns navigation and can close the open sheet itself. Finish
  // the import first so the test asserts its confirmation independently.
  await assertPublishedOnce(page, 'p-sub-1', false);
  await release(page, 'proxy_config_set_active');
  await expect(activeCard(page, 'Seed 1')).toBeVisible();
  await expect(inactiveCard(page, 'V2 concurrent')).toContainText('1024 个节点');
  expect(await page.evaluate(() => window.f3View.current())).toBe('seed-1');
  expect(await page.evaluate(() => window.f3View.nodes().every((tag) => tag.startsWith('seed-1-')))).toBe(true);
  expect(await page.evaluate(() => window.f3View.nodes().length)).toBe(1024);
  expect(await calls(page, 'proxy_config_set_active')).toEqual([{ id: 'seed-1' }]);
});

test('file upload via the same Sheet submits intact source and local rule/DNS choices', async ({ page }) => {
  await open(page, { profiles: 3 });
  await openAdd(page);
  const sheet = addSheet(page);
  await sheet.getByRole('radio', { name: '本地', exact: true }).click();
  const raw = JSON.stringify(content1024());
  await sheet.locator('input[type=file]').setInputFiles({ name: 'V2 file.json', mimeType: 'application/json', buffer: Buffer.from(raw) });
  await expect(page.locator('#profile-add-local-name')).toHaveValue('V2 file');
  await sheet.getByRole('button', { name: /高级选项/ }).click();
  await sheet.getByRole('switch', { name: '保留配置自带分流规则' }).click();
  await sheet.getByRole('switch', { name: '优先使用配置自带 DNS' }).click();
  await sheet.getByRole('button', { name: '添加所选文件', exact: true }).click();
  await assertPublishedOnce(page, 'p-file', true);
  await expect(activeCard(page, 'V2 file')).toContainText('1024 个节点');
  expect(await calls(page, 'proxy_config_import')).toEqual([{
    name: 'V2 file', content: raw, activate: true, preserveRules: false, preferProfileDns: true,
  }]);
  expect(await calls(page, 'proxy_config_set_active')).toEqual([]);
});
