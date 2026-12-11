import { expect, test } from '@playwright/test';

type Call = { command: string; args: Record<string, unknown> };
declare global {
  interface Window {
    desktopHost: { calls: Call[]; emitTraffic: () => void; rejectDns: () => void; holdRefresh: () => void; releaseRefresh: () => void };
  }
}

// Use the normal +page.svelte graph, with only the Tauri transport replaced.
function installDesktopHost() {
  const calls: Call[] = [];
  const callbacks = new Map<number, (event: unknown) => void>();
  const listeners = new Map<number, { event: string; handler: number }>();
  let nextId = 0;
  let fail = false;
  const liteOverview = new URLSearchParams(location.search).has('lite-overview');
  let refreshPromise: Promise<void> | undefined;
  let releaseRefresh: (() => void) | undefined;
  let dns = { servers: { test: { type: 'udp', host: '192.0.2.53', port: 53 } }, default_server: 'test', dispatch: [], answer: { type: 'real' } };
  const app = () => ({ schemaVersion: 2, activeProxyConfigId: liteOverview ? 'lite-fixture' : null,
    ui: { theme: 'light', uiMode: liteOverview ? 'lite' : 'pro', defaultRoute: liteOverview ? 'overview' : 'settings' },
    startup: { autoConnect: false }, core: { urlTest: { url: 'http://example.invalid/' } }, logs: { level: 'info', maxEntries: 500 },
    dns, dnsDisabled: false, dnsPreferClient: true, hosts: { entries: {}, files: [] }, userEndpoints: [], userRuleSets: [],
    systemProxy: { tun: { enabled: false, dnsHijack: false, appBypassMode: 'all', appBypassPackages: [] },
      bypassRules: [], localProxy: { host: '127.0.0.1', port: 7890 } } });
  const key = '["global"]';
  const payload = (bytes: string, rate: number) => ({
    loading: false, stale: false, streaming: true, resetting: false, error: null, result: null, order: [key],
    discovery: { supported: true, transport: 'ipc', admin: false, capabilities: { available: true, features: ['traffic_observation_v1'], buildFeatures: [],
      contracts: { capabilities: { current: 1, minimumSupported: 1 }, controlApi: { current: 2, minimumSupported: 2 } },
      trafficStatistics: { contract_version: 1, queries: ['traffic_stat', 'traffic_stats'], maximum_page_size: 64 } } },
    rows: { [key]: { snapshot: { scope: { kind: 'global' }, core_instance_id: 'test-core',
      stats_epoch: 'test-epoch', generation: null, epoch_started_at_unix_ms: '1000', sampled_at_monotonic_ns: '2000000000', sampled_at_unix_ms: '2000',
      planes: [{ plane: 'flow', accounting_basis: 'logical', source_roles: [], counters: { bytes_down: bytes, bytes_up: '0' },
        available_metrics: ['bytes_down','bytes_up'], resettable_metrics: [] }],
      activity: { active_stream_flows: '0', active_datagram_flows: '0', active_packet_routes: '0' }, reset_policy: 'none' },
      rates: { 'flow.bytes_down': rate, 'flow.bytes_up': 0 }, points: [], seenAt: 2000, baselineValid: true } },
  });
  const traffic = () => payload('2048', 1024);
  window.desktopHost = {
    calls,
    holdRefresh() { refreshPromise = new Promise<void>(resolve => { releaseRefresh = resolve; }); },
    releaseRefresh() { releaseRefresh?.(); },
    rejectDns() { fail = true; },
    emitTraffic() {
      for (const [id, listener] of listeners) {
        if (listener.event === 'gui:traffic-view') callbacks.get(listener.handler)?.({ id, event: listener.event, payload: payload('4096', 2048) });
      }
    },
  };
  Object.assign(window, { __TAURI_INTERNALS__: {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    transformCallback(callback?: (event: unknown) => void) { const id = ++nextId; if (callback) callbacks.set(id, callback); return id; },
    unregisterCallback(id: number) { callbacks.delete(id); },
    async invoke(command: string, args: Record<string, unknown> = {}) {
      calls.push({ command, args: structuredClone(args) });
      if (command === 'plugin:event|listen') { const id = ++nextId; listeners.set(id, { event: String(args.event), handler: Number(args.handler) }); return id; }
      if (command === 'plugin:event|unlisten') { listeners.delete(Number(args.eventId)); return null; }
      switch (command) {
        case 'app_config_get': return app();
        case 'app_config_update': {
          const patch = args.patch as { dns?: typeof dns };
          if (patch?.dns) {
            if (fail) throw { code: 'invalid_argument', message: 'DNS 候选拒绝，未写入测试配置' };
            dns = structuredClone(patch.dns);
          }
          return [app(), null];
        }
        case 'gui_interaction_surface_snapshot': return { navigation: ['overview','profiles','endpoints','rules','settings'].map(key => ({ key, visible: true, operable: true })), actions: [], features: [] };
        case 'gui_zero_capabilities': return { available: false, features: [], buildFeatures: [], globalLimitations: [], contracts: {} };
        case 'gui_connection_status': return { connected: false, coreAvailable: false, process: { state: 'not_started' } };
        case 'gui_core_overview': return { available: false, policyGroups: [], process: { state: 'not_started' } };
        case 'gui_tun_status': return { enabled: false, supported: true, ipv4Egress: { availability: 'available' }, ipv6Egress: { availability: 'unknown' } };
        case 'gui_policy_groups':
        case 'gui_config_policy_groups': case 'builtin_rule_set_list': return [];
        case 'gui_proxy_mode_status': return liteOverview ? { mode: 'rule' } : {};
        case 'gui_proxy_nodes': return liteOverview ? [{ tag: 'fixture-node', name: 'fixture-node', protocol: 'socks5' }] : [];
        case 'proxy_config_list': return liteOverview ? [{ id: 'lite-fixture', name: 'Fixture', revision: 1 }] : [];
        case 'gui_user_rule_sets_list': return { ruleSets: [], revision: '1' };
        case 'gui_traffic_subscribe_view': return traffic();
        case 'gui_traffic_refresh_view': await refreshPromise; return traffic();
        default: return null;
      }
    },
  }, __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} } });
}

test.beforeEach(async ({ page }) => {
  await page.route('**/*', route => new URL(route.request().url()).hostname === '127.0.0.1' ? route.continue() : route.abort());
  await page.addInitScript(installDesktopHost);
  await page.goto('/');
});

test('lite overview node action navigates to the dedicated Nodes page without sending a policy selection', async ({ page }) => {
  await page.goto('/?lite-overview');
  await page.getByRole('button', { name: '打开节点页面', exact: true }).click();
  await expect(page.getByRole('tab', { name: '节点', exact: true })).toHaveAttribute('aria-selected', 'true');
  const commands = await page.evaluate(() => window.desktopHost.calls.map(call => call.command));
  expect(commands).not.toContain('gui_select_policy');
});

test('desktop settings enters DNS, edits the saved resolver, and does not claim a rejected write succeeded', async ({ page }) => {
  await page.getByRole('button', { name: '域名解析', exact: true }).click();
  const edit = page.getByRole('button', { name: '编辑 test', exact: true });
  await edit.click();
  await page.getByRole('spinbutton', { name: '端口', exact: true }).fill('5353');
  await page.getByRole('button', { name: '保存修改', exact: true }).click();
  await page.getByRole('button', { name: '保存并应用', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.desktopHost.calls.findLast(call => call.command === 'app_config_update')?.args.patch)).toMatchObject({ dns: { servers: { test: { port: 5353 } } } });
  await edit.click();
  await page.getByRole('spinbutton', { name: '端口', exact: true }).fill('5354');
  await page.getByRole('button', { name: '保存修改', exact: true }).click();
  await page.evaluate(() => window.desktopHost.rejectDns());
  await page.getByRole('button', { name: '保存并应用', exact: true }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'DNS 候选拒绝，未写入测试配置' })).toBeVisible();
  await page.screenshot({ path: test.info().outputPath('desktop-dns-rejected.png') });
  await page.getByRole('button', { name: '放弃', exact: true }).click();
  await edit.click();
  await expect(page.getByRole('spinbutton', { name: '端口', exact: true })).toHaveValue('5353');
});

test('desktop endpoints traffic subscribes to the Rust view contract, renders push, and stops on navigation', async ({ page }) => {
  await page.getByRole('tab', { name: '端点', exact: true }).click();
  await page.getByRole('radio', { name: '流量统计', exact: true }).click();
  const row = page.getByRole('article', { name: '统计 全局' });
  await expect(row).toContainText('2.0 KB');
  await page.evaluate(() => window.desktopHost.holdRefresh());
  await page.getByRole('button', { name: '刷新统计', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.desktopHost.calls.some(call => call.command === 'gui_traffic_refresh_view'))).toBe(true);
  await page.evaluate(() => window.desktopHost.emitTraffic());
  await expect(row).toContainText('4.0 KB');
  await page.evaluate(async () => {
    window.desktopHost.releaseRefresh();
    await new Promise(requestAnimationFrame);
  });
  await expect(row).toContainText('4.0 KB');
  await page.getByRole('tab', { name: '设置', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.desktopHost.calls.findLast(call => call.command === 'gui_traffic_subscribe_view')?.args.active)).toBe(false);
  const commands = await page.evaluate(() => window.desktopHost.calls.map(call => call.command));
  expect(commands).toContain('gui_traffic_subscribe_view');
  expect(commands).not.toContain('gui_traffic_page');
});
