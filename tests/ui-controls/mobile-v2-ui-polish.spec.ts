import { test, expect, type Page } from '@playwright/test';

interface PolishFixtureCall {
  command: string;
  args?: Record<string, unknown>;
}

async function openUiPolishFixture(
  page: Page,
  view: 'add-sheet' | 'nodes' | 'connections' | 'settings' | 'tun' | 'advanced' | 'connection-animation-settings',
  options?: {
    dualStackOverride?: boolean;
    sniff?: boolean;
    sniffOverrideDestination?: boolean;
    connected?: boolean;
    initialConnections?: Array<Record<string, unknown>>;
    dogStyle?: 'yellow' | 'black' | 'brown' | 'crab';
  },
) {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript((opts: {
    dualStackOverride?: boolean;
    sniff?: boolean;
    sniffOverrideDestination?: boolean;
    connected?: boolean;
    initialConnections?: Array<Record<string, unknown>>;
    dogStyle?: 'yellow' | 'black' | 'brown' | 'crab';
  }) => {
    if (opts.dogStyle) {
      try {
        window.localStorage.setItem('zero.mobile.connectionDogStyle', opts.dogStyle);
      } catch {
        // Ignore storage errors in restricted contexts
      }
    }
    const calls: PolishFixtureCall[] = [];
    const connected = Boolean(opts.connected);
    let liveConnections: Array<Record<string, unknown>> = Array.isArray(opts.initialConnections)
      ? opts.initialConnections.map((item) => ({ ...item }))
      : [];
    const tunState = {
      enabled: false,
      mtu: 1500,
      dualStack: opts.dualStackOverride ?? true,
      dnsHijack: true,
      bypassLan: true,
      sniff: opts.sniff ?? true,
      sniffOverrideDestination: opts.sniffOverrideDestination ?? true,
      strictRoute: true,
      bypassCidrs: [] as string[],
      bypassDomains: [] as string[],
      excludePackages: [] as string[],
    };
    const clientEdits: Record<string, unknown> = {};
    if (typeof opts.dualStackOverride === 'boolean') {
      clientEdits['tun.dualStack'] = opts.dualStackOverride;
    }

    (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls = calls;
    (
      window as unknown as {
        __setFixtureConnections: (rows: Array<Record<string, unknown>>) => void;
      }
    ).__setFixtureConnections = (rows) => {
      liveConnections = rows.map((item) => ({ ...item }));
    };
    (
      window as unknown as {
        __TAURI_INTERNALS__: {
          invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
        };
      }
    ).__TAURI_INTERNALS__ = {
      invoke: async (command, args) => {
        calls.push({ command, args });
        switch (command) {
          case 'gui_mobile_platform_snapshot':
            return {
              platform: 'android',
              mobile: true,
              minimumAndroidApi: 24,
              runtimeOwner: 'android-vpn-service',
              bundledKernelAvailable: true,
              coreDistribution: 'bundled-with-application',
              adaptationState: 'adapted',
              vpnSupported: true,
              reason: null,
              kernelState: connected ? 'ready' : 'idle',
              vpnState: connected ? 'taken-over' : 'off',
              observationState: connected ? 'active' : 'idle',
              coreInstanceId: connected ? 'fixture-core-1' : null,
              profileId: connected ? 'prof-1' : null,
              configRevision: connected ? 'rev-1' : null,
              unsupportedCapabilities: [],
            };
          case 'get_mobile_system_integration_status':
            return {
              ignoringBatteryOptimizations: true,
              autoStartEnabled: false,
              manufacturer: 'Fixture',
              oemBatteryAvailable: false,
              autoStartSettingsAvailable: false,
            };
          case 'gui_proxy_mode_status':
            return { currentMode: 'rule', requiresReconnect: false };
          case 'gui_connection_status':
            return {
              connected,
              state: connected ? 'connected' : 'disconnected',
              stage: connected ? 'connected' : 'disconnected',
              core_available: true,
              process: { state: connected ? 'running' : 'not_started', kernel: 'zero' },
              system_proxy: null,
              system_proxy_owned: false,
              health: { healthy: connected, engine_version: '0.0.3-fixture', outbound_devices: [] },
              stats: { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 },
              active_proxy_config_id: 'prof-1',
              local_proxy_host: '127.0.0.1',
              local_proxy_port: 7890,
              last_error: null,
            };
          case 'gui_self_test_snapshot':
            return { activeProxyConfigId: 'prof-1', coreAvailable: true, blockingIssues: [] };
          case 'gui_core_overview':
            return {
              available: true,
              process: { state: connected ? 'running' : 'not_started', kernel: 'zero' },
              health: { healthy: connected, engine_version: '0.0.3-fixture', outbound_devices: [] },
              stats: { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 },
              policy_groups: [],
            };
          case 'gui_connections':
            return {
              items: liveConnections,
              total: liveConnections.length,
              limit: 80,
            };
          case 'app_config_get':
            return {
              version: 1,
              activeProxyConfigId: 'prof-1',
              tun: { ...tunState },
              clientEdits: { ...clientEdits },
              dns: {
                enabled: false,
                listen: '127.0.0.1:5353',
                fakeIpEnabled: false,
                servers: [],
              },
              localProxy: { host: '127.0.0.1', port: 7890 },
            };
          case 'app_config_apply_tun': {
            const patch = (args?.tun ?? {}) as Record<string, unknown>;
            if (typeof patch.sniff === 'boolean') {
              tunState.sniff = patch.sniff;
              clientEdits['tun.sniff'] = patch.sniff;
            }
            if (typeof patch.sniffOverrideDestination === 'boolean') {
              tunState.sniffOverrideDestination = patch.sniffOverrideDestination;
              clientEdits['tun.sniffOverrideDestination'] = patch.sniffOverrideDestination;
            }
            if (typeof patch.dualStack === 'boolean') {
              tunState.dualStack = patch.dualStack;
              clientEdits['tun.dualStack'] = patch.dualStack;
            }
            if (typeof patch.mtu === 'number') {
              tunState.mtu = patch.mtu;
              clientEdits['tun.mtu'] = patch.mtu;
            }
            return {
              version: 1,
              activeProxyConfigId: 'prof-1',
              tun: { ...tunState },
              clientEdits: { ...clientEdits },
            };
          }
          case 'proxy_configs_list':
          case 'proxy_config_list':
          case 'subscriptions_list':
          case 'subscription_list':
          case 'rule_set_list':
          case 'plugins_list':
          case 'gui_list_rules':
          case 'gui_list_policy_groups':
          case 'gui_policy_groups':
          case 'gui_config_policy_groups':
          case 'gui_proxy_nodes':
            return [];
          case 'logs_list':
          case 'logs_query':
            return { items: [], hasMore: false };
          case 'gui_traffic_snapshot':
            return { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 };
          case 'tun_get_status':
            return {
              supported: true,
              enabled: false,
              running: false,
              available: true,
              interface_name: null,
              system_proxy_supported: false,
              system_proxy_enabled: false,
              dual_stack: tunState.dualStack,
              mtu: tunState.mtu,
              bypass_lan: tunState.bypassLan,
            };
          case 'gui_probe_settings_get':
            return { url: 'https://www.gstatic.com/generate_204', timeoutMs: 5000 };
          case 'mobile_get_effective_dns_snapshot':
            return {
              dns: { enabled: false, dnsHijack: true, config: null },
              digest: 'fixture-dns-digest',
            };
          case 'profile_settings_get':
          case 'gui_get_active_profile_settings':
            return {
              profileId: 'prof-1',
              editedFields: [],
              applied: false,
              settings: {
                tun: {
                  mtu: tunState.mtu,
                  dualStack: tunState.dualStack,
                  dnsHijack: tunState.dnsHijack,
                  bypassLan: tunState.bypassLan,
                  sniff: tunState.sniff,
                  sniffOverrideDestination: tunState.sniffOverrideDestination,
                },
              },
            };
          default:
            return null;
        }
      },
    };
  }, options ?? {});

  await page.goto(`/mobile-v2-ui-polish.html?view=${view}`);
  await expect(page.locator('[data-fixture-ready="true"]')).toBeVisible();
}

test.describe('Mobile v2 UI Polish, Settings Grouping & Zero Core Sniffing', () => {
  test('ProfileAddSheet active blue ring follows user selection cleanly across remote & local cards', async ({ page }) => {
    await openUiPolishFixture(page, 'add-sheet');

    // Default active card on open is "订阅链接或内容"
    const activeCards = page.locator('[data-active-card="true"]');
    await expect(activeCards).toHaveCount(1);
    await expect(activeCards.first()).toContainText('订阅链接或内容');
    const ringShadow = await activeCards.first().evaluate((el) => getComputedStyle(el).boxShadow);
    expect(ringShadow).not.toBe('none');

    // Click "名称" card -> ring transfers cleanly
    await page.locator('#profile-add-remote-name').click();
    await expect(activeCards).toHaveCount(1);
    await expect(activeCards.first()).toContainText('名称');

    // Click "自动更新" -> ring transfers cleanly
    await page.getByRole('button', { name: /自动更新/ }).click();
    await expect(activeCards).toHaveCount(1);
    await expect(activeCards.first()).toContainText('自动更新');

    // Click "使用代理拉取订阅" -> ring transfers cleanly
    await page.getByText('使用代理拉取订阅').click();
    await expect(activeCards).toHaveCount(1);
    await expect(activeCards.first()).toContainText('使用代理拉取订阅');

    // Click "高级选项" -> ring transfers cleanly
    await page.getByRole('button', { name: /高级选项/ }).click();
    await expect(activeCards).toHaveCount(1);
    await expect(activeCards.first()).toContainText('高级选项');

    // Switch to "本地" tab -> entry list has no active card ring by default; local cards remain activatable
    await page.getByRole('radio', { name: '本地' }).click();
    await expect(activeCards).toHaveCount(0);
    await expect(page.getByRole('button', { name: /从文件导入/ })).toBeVisible();

    // Click local "名称" card -> ring activates cleanly
    await page.locator('#profile-add-local-name').click();
    await expect(activeCards).toHaveCount(1);
    await expect(activeCards.first()).toContainText('名称');
  });

  test('SettingsView groups Logs under Tools, renders inline node-icon subtitle, and opens Advanced Settings with real sniffing', async ({ page }) => {
    await openUiPolishFixture(page, 'settings');

    // "日志" resides inside "工具" section (not "关于")
    const toolsHeading = page.getByText('工具', { exact: true });
    const aboutHeading = page.getByText('关于', { exact: true });
    const logsRow = page.getByRole('button', { name: /日志/ });
    await expect(toolsHeading).toBeVisible();
    await expect(aboutHeading).toBeVisible();
    await expect(logsRow).toBeVisible();

    const toolsBox = await toolsHeading.boundingBox();
    const aboutBox = await aboutHeading.boundingBox();
    const logsBox = await logsRow.boundingBox();
    expect(toolsBox && aboutBox && logsBox).toBeTruthy();
    expect(logsBox!.y).toBeGreaterThan(toolsBox!.y);
    expect(logsBox!.y).toBeLessThan(aboutBox!.y);

    // Inline node-icon subtitle, no external footnote, no grayed-out Sniff row
    await expect(page.getByText('字母或国旗，未识别显示默认图标')).toBeVisible();
    await expect(page.getByText('认不出地区的节点，会显示默认小图标')).toHaveCount(0);
    await expect(page.getByText('暂未开放')).toHaveCount(0);

    // Open "高级设置" from SettingsView
    await page.getByRole('button', { name: /高级设置/ }).click();
    await expect(page.getByRole('heading', { name: '高级设置' })).toBeVisible();
    await expect(page.getByRole('switch', { name: '流量嗅探' })).toBeVisible();
    await expect(page.getByRole('switch', { name: '嗅探结果覆盖目标地址' })).toBeVisible();
    await expect(page.getByText('MTU 与绕过规则')).toBeVisible();

    // Toggling "流量嗅探" off calls app_config_apply_tun with sniff: false and disables override toggle
    const sniffSwitch = page.getByRole('switch', { name: '流量嗅探' });
    const overrideSwitch = page.getByRole('switch', { name: '嗅探结果覆盖目标地址' });
    await expect(sniffSwitch).toHaveAttribute('aria-checked', 'true');
    await expect(overrideSwitch).toHaveAttribute('aria-checked', 'true');
    await expect(overrideSwitch).toBeEnabled();

    await sniffSwitch.click();
    await expect(sniffSwitch).toHaveAttribute('aria-checked', 'false');
    await expect(overrideSwitch).toBeDisabled();

    const calls = await page.evaluate(
      () => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls,
    );
    const sniffApply = calls.find(
      (entry) =>
        entry.command === 'app_config_apply_tun' &&
        (entry.args?.tun as Record<string, unknown> | undefined)?.sniff === false,
    );
    expect(sniffApply).toBeTruthy();
  });

  test('TunDetailView hides MTU/bypass, shows honest Android interface mode, and syncs clientEdits dualStack', async ({ page }) => {
    await openUiPolishFixture(page, 'tun', { dualStackOverride: false });

    await expect(page.getByText('MTU 与绕过规则')).toHaveCount(0);
    const interfaceModeRow = page.locator('div', { has: page.getByText('接口模式', { exact: true }) }).last();
    await expect(interfaceModeRow).toContainText('本地代理端口');
    await expect(interfaceModeRow).not.toContainText('系统代理');

    // IPv6 toggle reflects clientEdits["tun.dualStack"] = false
    const ipv6Switch = page.getByRole('switch', { name: /IPv6/ });
    await expect(ipv6Switch).toHaveAttribute('aria-checked', 'false');
  });

  test('Plan C compact centered 48px headers on Nodes, Connections, and Settings never overlap actions', async ({ page }) => {
    // 1. NodesView
    await openUiPolishFixture(page, 'nodes');
    const nodesHeader = page.locator('header').first();
    const nodesTitle = page.getByRole('heading', { name: '节点', exact: true });
    const nodesProbeBtn = page.getByRole('button', { name: '全部测速' });
    const nhBox = await nodesHeader.boundingBox();
    const ntBox = await nodesTitle.boundingBox();
    const npBox = await nodesProbeBtn.boundingBox();
    expect(nhBox && ntBox && npBox).toBeTruthy();
    expect(nhBox!.height).toBeLessThanOrEqual(52);
    expect(Math.abs(ntBox!.x + ntBox!.width / 2 - 195)).toBeLessThanOrEqual(2);
    expect(ntBox!.x + ntBox!.width).toBeLessThan(npBox!.x - 8);

    // 2. ConnectionsView (centered 48px title only; batch-close button removed)
    await openUiPolishFixture(page, 'connections');
    const connHeader = page.locator('header').first();
    const connTitle = page.getByRole('heading', { name: '连接', exact: true });
    await expect(page.getByRole('button', { name: '批量关闭' })).toHaveCount(0);
    const chBox = await connHeader.boundingBox();
    const ctBox = await connTitle.boundingBox();
    expect(chBox && ctBox).toBeTruthy();
    expect(chBox!.height).toBeLessThanOrEqual(52);
    expect(Math.abs(ctBox!.x + ctBox!.width / 2 - 195)).toBeLessThanOrEqual(2);

    // 3. SettingsView
    await openUiPolishFixture(page, 'settings');
    const setHeader = page.locator('header').first();
    const setTitle = page.getByRole('heading', { name: '设置', exact: true });
    const shBox = await setHeader.boundingBox();
    const stBox = await setTitle.boundingBox();
    expect(shBox && stBox).toBeTruthy();
    expect(shBox!.height).toBeLessThanOrEqual(52);
    expect(Math.abs(stBox!.x + stBox!.width / 2 - 195)).toBeLessThanOrEqual(2);
  });

  test('ConnectionDogStage runs bidirectional round-trips while transferring across Yellow/Black/Cocoa (outbound -> visible wait -> return -> re-depart -> stop on idle/close, max 8 concurrent)', async ({ page }) => {
    test.setTimeout(75_000);
    const baseTime = Date.now() - 30_000;
    const existingProxy = {
      flowId: 'existing-yt-1',
      targetHost: 'youtube.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '香港 01',
      policyTag: '流媒体',
      processName: 'YouTube',
      bytesDown: 8_200_000,
      bytesUp: 310_000,
      throughputDownBps: 1_200_000,
      throughputUpBps: 40_000,
      startedAtUnixMs: baseTime,
      durationMs: 30_000,
    };
    const existingDirect = {
      flowId: 'existing-direct-1',
      targetHost: 'www.baidu.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: 'direct',
      outboundTag: 'direct',
      policyTag: 'direct',
      processName: 'Chrome',
      bytesDown: 220_000,
      bytesUp: 14_000,
      startedAtUnixMs: baseTime + 5_000,
      durationMs: 25_000,
    };

    const pushConnections = async (items: Array<Record<string, unknown>>) => {
      await page.evaluate(async (nextItems) => {
        (
          window as unknown as {
            __setFixtureConnections: (rows: Array<Record<string, unknown>>) => void;
            __mobileUiPolishFixture: { refreshLiveConnections: () => Promise<void> };
          }
        ).__setFixtureConnections(nextItems);
        await (
          window as unknown as {
            __mobileUiPolishFixture: { refreshLiveConnections: () => Promise<void> };
          }
        ).__mobileUiPolishFixture.refreshLiveConnections();
      }, items);
    };

    await openUiPolishFixture(page, 'connections', {
      connected: true,
      initialConnections: [existingProxy, existingDirect],
      dogStyle: 'yellow',
    });

    const stage = page.locator('[data-connections-dog-stage]');
    await expect(stage).toBeVisible();
    await expect(stage).toHaveAttribute('data-dog-style', 'yellow');

    // 1. Existing connections on page entry must NOT replay animations or lock a default active card
    await page.waitForTimeout(200);
    await expect(stage).toHaveAttribute('data-active-dog-count', '0');
    await expect(stage.locator('[data-dog-actor]')).toHaveCount(0);
    await expect(stage.locator('[data-stage-card][data-active="true"]')).toHaveCount(0);

    // 2. New request with bytesDown = 0 runs outbound along its own direct route with white bone,
    //    reaches destination, and WAITS at destination (no fixed-timer return, no vanish)
    const waitingDirect = {
      flowId: 'live-wait-direct-2',
      targetHost: 'baidu.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: 'direct',
      outboundTag: 'direct',
      policyTag: 'direct',
      processName: 'Chrome',
      bytesDown: 0,
      bytesUp: 512,
      throughputDownBps: 0,
      throughputUpBps: 512,
      startedAtUnixMs: Date.now(),
      durationMs: 200,
    };
    await pushConnections([existingProxy, existingDirect, waitingDirect]);

    const waitDog = stage.locator('[data-dog-actor][data-flow-id="live-wait-direct-2"]');
    await expect(waitDog).toHaveCount(1);
    await expect(waitDog).toHaveAttribute('data-run-phase', 'outbound');
    await expect(waitDog).toHaveAttribute('data-route-stations', 'proc:chrome|rule:直连|node:direct');
    await expect(waitDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');
    await expect(stage.locator('[data-stage-wire="running"][data-wire-id="rule:直连->node:direct"]')).toHaveCount(1);

    // Wait for slow 2-segment outbound (~4120ms at 512 B/s) to finish and enter waiting at destination station
    await expect(waitDog).toHaveAttribute('data-run-phase', 'waiting', { timeout: 6500 });
    await expect(waitDog).toHaveAttribute('data-waiting-station', 'node:direct');
    await expect(stage).toHaveAttribute('data-waiting-dog-count', '1');
    await expect(waitDog).toHaveAttribute('opacity', '1.000');
    await expect(waitDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');
    const waitDogTransform1 = (await waitDog.getAttribute('transform')) ?? '';
    expect(waitDogTransform1).toContain('scale(1, 1)');
    const directCard = stage.locator('[data-stage-card="node"][data-stage-card-id="node:direct"]');
    const waitShadow = await directCard.evaluate((el) => el.style.boxShadow);
    expect(waitShadow).toContain('var(--m-stage-active-shadow)');
    const directCardBox = await directCard.boundingBox();
    const waitDogBox = await waitDog.boundingBox();
    expect(directCardBox && waitDogBox).toBeTruthy();
    expect(waitDogBox!.x + waitDogBox!.width).toBeLessThanOrEqual(directCardBox!.x + 1);

    // Upload-only update + waiting 700ms must stay 'waiting', remain visible & stationary (never returns on upload or fixed timer)
    await pushConnections([
      existingProxy,
      existingDirect,
      { ...waitingDirect, bytesUp: 4096, throughputUpBps: 2048, bytesDown: 0, throughputDownBps: 0 },
    ]);
    await page.waitForTimeout(700);
    await expect(waitDog).toHaveAttribute('data-run-phase', 'waiting');
    await expect(waitDog).toHaveAttribute('data-waiting-station', 'node:direct');
    await expect(waitDog).toHaveAttribute('opacity', '1.000');
    await expect(waitDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');
    const waitDogTransform2 = (await waitDog.getAttribute('transform')) ?? '';
    expect(waitDogTransform2).toBe(waitDogTransform1);

    // 3. Return data arrives (bytesDown increases 0 -> 4096) AND transfer keeps going: returns along SAME route with meat-bone,
    //    then upon returning to origin starts Trip 2 outbound along the exact same route (white bone, facing right)
    await pushConnections([
      existingProxy,
      existingDirect,
      { ...waitingDirect, bytesDown: 4096, bytesUp: 4096, throughputDownBps: 0, throughputUpBps: 0 },
    ]);
    await expect(waitDog).toHaveAttribute('data-run-phase', 'returning');
    await expect(waitDog).toHaveAttribute('data-trip-count', '1');
    await expect(waitDog).toHaveAttribute('data-route-stations', 'proc:chrome|rule:直连|node:direct');
    await expect(waitDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '1');

    // Verify dog faces left (scale(-1, 1)) while returning, and push continued download bytes mid-return
    await page.waitForTimeout(350);
    const returnTransform = await waitDog.getAttribute('transform');
    expect(returnTransform ?? '').toContain('scale(-1, 1)');
    await pushConnections([
      existingProxy,
      existingDirect,
      { ...waitingDirect, bytesDown: 8192, bytesUp: 4096, throughputDownBps: 4096, throughputUpBps: 0 },
    ]);
    await expect(waitDog).toHaveAttribute('data-continue-transferring', 'true');

    // Trip 1 return completes -> launches Trip 2 outbound along the exact same route (white bone, facing right)
    await expect(waitDog).toHaveAttribute('data-trip-count', '2', { timeout: 6500 });
    await expect(waitDog).toHaveAttribute('data-run-phase', 'outbound');
    await expect(waitDog).toHaveAttribute('data-route-stations', 'proc:chrome|rule:直连|node:direct');
    await expect(waitDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');

    // Pause download on Trip 2 (bytes unchanged, rates 0) -> arrives at destination and WAITS visibly again
    await pushConnections([
      existingProxy,
      existingDirect,
      { ...waitingDirect, bytesDown: 8192, bytesUp: 4096, throughputDownBps: 0, throughputUpBps: 0 },
    ]);
    await expect(waitDog).toHaveAttribute('data-run-phase', 'waiting', { timeout: 6500 });
    await expect(waitDog).toHaveAttribute('data-trip-count', '2');
    await expect(waitDog).toHaveAttribute('opacity', '1.000');
    await expect(waitDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');

    // New download arrives on Trip 2 with 0 ongoing rates -> returns with meat-bone and departs cleanly when idle (no fixed-timer loop!)
    await pushConnections([
      existingProxy,
      existingDirect,
      { ...waitingDirect, bytesDown: 12_288, bytesUp: 4096, throughputDownBps: 0, throughputUpBps: 0 },
    ]);
    await expect(waitDog).toHaveAttribute('data-run-phase', 'returning');
    await expect(waitDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '1');
    await expect(waitDog).toHaveCount(0, { timeout: 6500 });
    await expect(stage).toHaveAttribute('data-active-dog-count', '0');
    await page.waitForTimeout(300);
    await expect(stage.locator('[data-dog-actor]')).toHaveCount(0);

    // 4. Switch to Cocoa ('brown'): mid-outbound return data does NOT U-turn mid-way;
    //    finishes outbound -> returns -> starts Trip 2 outbound on upload continuation -> closes mid-outbound and departs upon arrival
    await page.evaluate(() => {
      (
        window as unknown as {
          __mobileUiPolishFixture: { setConnectionDogStyle: (style: 'yellow' | 'black' | 'brown') => void };
        }
      ).__mobileUiPolishFixture.setConnectionDogStyle('brown');
    });
    await expect(stage).toHaveAttribute('data-dog-style', 'brown');

    const earlyDataProxy = {
      flowId: 'live-early-cocoa-3',
      targetHost: 'youtube.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '日本 02',
      policyTag: '流媒体',
      processName: 'YouTube',
      bytesDown: 0,
      bytesUp: 300,
      throughputDownBps: 0,
      throughputUpBps: 0,
      startedAtUnixMs: Date.now(),
      durationMs: 100,
    };
    const baseList = [
      existingProxy,
      existingDirect,
      { ...waitingDirect, bytesDown: 12_288, bytesUp: 4096, throughputDownBps: 0, throughputUpBps: 0 },
    ];
    await pushConnections([...baseList, earlyDataProxy]);

    const cocoaDog = stage.locator('[data-dog-actor][data-flow-id="live-early-cocoa-3"]');
    await expect(cocoaDog).toHaveCount(1);
    await expect(cocoaDog).toHaveAttribute('data-run-phase', 'outbound');
    await expect(cocoaDog).toHaveAttribute('data-return-ready', 'false');

    // Push return data while outbound is only ~20% done -> must latch returnReady=true WITHOUT U-turning mid-way!
    await page.waitForTimeout(450);
    await pushConnections([
      ...baseList,
      { ...earlyDataProxy, bytesDown: 2048, bytesUp: 300, throughputDownBps: 0, throughputUpBps: 0 },
    ]);
    await expect(cocoaDog).toHaveAttribute('data-return-ready', 'true');
    await expect(cocoaDog).toHaveAttribute('data-run-phase', 'outbound');
    await expect(cocoaDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');

    // After finishing outbound, Cocoa enters returning with meat-bone; upload continues mid-return -> launches Trip 2 outbound
    await expect(cocoaDog).toHaveAttribute('data-run-phase', 'returning', { timeout: 6500 });
    await expect(cocoaDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '1');
    await pushConnections([
      ...baseList,
      { ...earlyDataProxy, bytesDown: 2048, bytesUp: 2048, throughputDownBps: 0, throughputUpBps: 1024 },
    ]);
    await expect(cocoaDog).toHaveAttribute('data-continue-transferring', 'true');
    await expect(cocoaDog).toHaveAttribute('data-trip-count', '2', { timeout: 6500 });
    await expect(cocoaDog).toHaveAttribute('data-run-phase', 'outbound');
    await expect(cocoaDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');

    // Connection ends mid-outbound on Trip 2 without Trip 2 return data -> finishes current outbound leg and leaves cleanly
    await pushConnections(baseList);
    await expect(cocoaDog).toHaveCount(0, { timeout: 6500 });

    // 5. Switch to Black ('black'), verify concurrent distinct routes (chained + direct), max-8 cap,
    //    bidirectional Trip 2 via throughputDownBps > 0, and clean exit when closed mid-return
    await page.evaluate(() => {
      (
        window as unknown as {
          __mobileUiPolishFixture: { setConnectionDogStyle: (style: 'yellow' | 'black' | 'brown') => void };
        }
      ).__mobileUiPolishFixture.setConnectionDogStyle('black');
    });
    await expect(stage).toHaveAttribute('data-dog-style', 'black');

    const burstBase = Date.now() + 500;
    const burstFlows = Array.from({ length: 9 }, (_, i) => ({
      flowId: `burst-black-${i + 1}`,
      targetHost: i === 8 ? 'chat.openai.com' : i % 2 === 0 ? 'youtube.com' : 'baidu.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: i === 8 ? 'AI 服务' : i % 2 === 0 ? '流媒体' : 'direct',
      outboundTag: i === 8 ? '新加坡 静态出口' : i % 2 === 0 ? '香港 01' : 'direct',
      policyTag: i === 8 ? 'AI 服务' : i % 2 === 0 ? '流媒体' : 'direct',
      processName: i === 8 ? 'Discord' : i % 2 === 0 ? 'YouTube' : 'Chrome',
      relayChain: i === 8 ? ['香港 01', '新加坡 静态出口'] : undefined,
      bytesDown: 0,
      bytesUp: 256,
      throughputDownBps: 0,
      throughputUpBps: 0,
      startedAtUnixMs: burstBase + i * 20,
      durationMs: 100,
    }));
    await pushConnections([...baseList, ...burstFlows]);

    await expect(stage).toHaveAttribute('data-active-dog-count', '8');
    await expect(stage.locator('[data-dog-actor]')).toHaveCount(8);
    await expect(stage.locator('[data-dog-actor][data-flow-id="burst-black-1"]')).toHaveCount(0);
    const blackChainedDog = stage.locator('[data-dog-actor][data-flow-id="burst-black-9"]');
    await expect(blackChainedDog).toHaveAttribute(
      'data-route-stations',
      'proc:discord|rule:AI 服务|relay:香港 01|node:新加坡 静态出口',
    );

    // Wait for Black chained dog (3-seg at 0 B/s = ~6600ms) to reach destination and wait, then trigger return via throughputDownBps > 0 alone
    await expect(blackChainedDog).toHaveAttribute('data-run-phase', 'waiting', { timeout: 8500 });
    await expect(blackChainedDog).toHaveAttribute('data-waiting-station', 'node:新加坡 静态出口');

    await pushConnections([
      ...baseList,
      ...burstFlows.map((flow) =>
        flow.flowId === 'burst-black-9'
          ? { ...flow, bytesDown: 0, throughputDownBps: 120_000 }
          : flow,
      ),
    ]);
    await expect(blackChainedDog).toHaveAttribute('data-run-phase', 'returning');
    await expect(blackChainedDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '1');
    // Because throughputDownBps > 0 remains active, Black chained dog keeps its Trip 1 locked speed (~6600ms) on return, then starts Trip 2 outbound along the exact same 4-col route
    await expect(blackChainedDog).toHaveAttribute('data-trip-count', '2', { timeout: 8500 });
    await expect(blackChainedDog).toHaveAttribute('data-run-phase', 'outbound');
    await expect(blackChainedDog).toHaveAttribute(
      'data-route-stations',
      'proc:discord|rule:AI 服务|relay:香港 01|node:新加坡 静态出口',
    );
    // Close burst-black-9 after it enters Trip 2 returning -> finishes current returning leg and departs without starting Trip 3
    await pushConnections([
      ...baseList,
      ...burstFlows.map((flow) =>
        flow.flowId === 'burst-black-9'
          ? { ...flow, bytesDown: 4096, throughputDownBps: 120_000 }
          : flow,
      ),
    ]);
    await expect(blackChainedDog).toHaveAttribute('data-run-phase', 'returning', { timeout: 6000 });
    await pushConnections([
      ...baseList,
      ...burstFlows.filter((flow) => flow.flowId !== 'burst-black-9'),
    ]);
    await expect(blackChainedDog).toHaveCount(0, { timeout: 6000 });

    // Tap-to-focus still works and toggles off cleanly on second tap
    const directStageCard = stage.locator('[data-stage-card="node"][data-stage-card-id="node:direct"]');
    await directStageCard.click();
    await expect(directStageCard).toHaveAttribute('data-active', 'true');
    await directStageCard.click();
    await expect(directStageCard).toHaveAttribute('data-active', 'false');
  });

  test('ConnectionAnimationSettingsView renders 2x2 grid with Crab in bottom-right, and Crab walks cup-less outbound and with teacup returning on real download data', async ({ page }) => {
    // 1. Settings page 2x2 layout: Yellow (TL), Black (TR), Cocoa (BL), Crab (BR), default Yellow
    await openUiPolishFixture(page, 'connection-animation-settings');

    const group = page.getByRole('radiogroup', { name: '选择动画' });
    await expect(group).toBeVisible();
    await expect(group).toHaveClass(/grid-cols-2/);

    const yellowItem = page.getByRole('radio', { name: 'Yellow' });
    const blackItem = page.getByRole('radio', { name: 'Black' });
    const cocoaItem = page.getByRole('radio', { name: 'Cocoa' });
    const crabItem = page.getByRole('radio', { name: 'Crab' });
    await expect(yellowItem).toHaveAttribute('aria-checked', 'true');
    await expect(blackItem).toBeVisible();
    await expect(cocoaItem).toBeVisible();
    await expect(crabItem).toBeVisible();
    await expect(crabItem.locator('[data-crab-front-portrait]')).toHaveCount(1);

    // Verify exact 2x2 geometry (top row Yellow & Black, bottom row Cocoa & Crab)
    const yBox = await yellowItem.boundingBox();
    const bBox = await blackItem.boundingBox();
    const cBox = await cocoaItem.boundingBox();
    const crBox = await crabItem.boundingBox();
    expect(yBox && bBox && cBox && crBox).toBeTruthy();
    expect(Math.abs(yBox!.y - bBox!.y)).toBeLessThanOrEqual(4);
    expect(bBox!.x).toBeGreaterThan(yBox!.x);
    expect(Math.abs(cBox!.y - crBox!.y)).toBeLessThanOrEqual(4);
    expect(cBox!.y).toBeGreaterThan(yBox!.y + 40);
    expect(crBox!.x).toBeGreaterThan(cBox!.x);

    // Selecting Crab updates radio state & persists 'crab' in localStorage
    await crabItem.click();
    await expect(crabItem).toHaveAttribute('aria-checked', 'true');
    const savedStyle = await page.evaluate(() => window.localStorage.getItem('zero.mobile.connectionDogStyle'));
    expect(savedStyle).toBe('crab');

    // 2. Connections stage with Crab: outbound cup-less -> wait at destination -> return with teacup on real download data -> leave without looping
    const baseTime = Date.now() - 30_000;
    const existingYt = {
      flowId: 'crab-existing-yt',
      targetHost: 'youtube.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '香港 01',
      policyTag: '流媒体',
      processName: 'YouTube',
      bytesDown: 6_400_000,
      bytesUp: 240_000,
      throughputDownBps: 900_000,
      throughputUpBps: 30_000,
      startedAtUnixMs: baseTime,
      durationMs: 30_000,
    };
    const existingIg = {
      flowId: 'crab-existing-ig',
      targetHost: 'instagram.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '日本 02',
      policyTag: '流媒体',
      processName: 'Instagram',
      bytesDown: 1_200_000,
      bytesUp: 48_000,
      throughputDownBps: 320_000,
      throughputUpBps: 12_000,
      startedAtUnixMs: baseTime + 2_000,
      durationMs: 28_000,
    };

    const pushConnections = async (items: Array<Record<string, unknown>>) => {
      await page.evaluate(async (nextItems) => {
        (
          window as unknown as {
            __setFixtureConnections: (rows: Array<Record<string, unknown>>) => void;
            __mobileUiPolishFixture: { refreshLiveConnections: () => Promise<void> };
          }
        ).__setFixtureConnections(nextItems);
        await (
          window as unknown as {
            __mobileUiPolishFixture: { refreshLiveConnections: () => Promise<void> };
          }
        ).__mobileUiPolishFixture.refreshLiveConnections();
      }, items);
    };

    await openUiPolishFixture(page, 'connections', {
      connected: true,
      initialConnections: [existingYt, existingIg],
      dogStyle: 'crab',
    });

    const stage = page.locator('[data-connections-dog-stage]');
    await expect(stage).toHaveAttribute('data-dog-style', 'crab');
    await page.waitForTimeout(180);
    await expect(stage).toHaveAttribute('data-active-dog-count', '0');

    // New Instagram -> 流媒体 -> 日本 02 request with bytesDown = 0: crab walks OUTBOUND WITHOUT teacup
    const crabFlow = {
      flowId: 'live-crab-flow-1',
      targetHost: 'instagram.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '日本 02',
      policyTag: '流媒体',
      processName: 'Instagram',
      bytesDown: 0,
      bytesUp: 640,
      throughputDownBps: 0,
      throughputUpBps: 640,
      startedAtUnixMs: Date.now(),
      durationMs: 120,
    };
    await pushConnections([existingYt, existingIg, crabFlow]);

    const crabActor = stage.locator('[data-dog-actor][data-flow-id="live-crab-flow-1"]');
    await expect(crabActor).toHaveCount(1);
    await expect(crabActor).toHaveAttribute('data-run-phase', 'outbound');
    await expect(crabActor).toHaveAttribute('data-route-stations', 'proc:instagram|rule:流媒体|node:日本 02');

    // Wait briefly into mid-wire outbound: must be cup-less, upright front-3/4 (scale(1, 1), no rotate)
    await page.waitForTimeout(420);
    await expect(crabActor).toHaveAttribute('data-crab-cup', 'false');
    await expect(crabActor.locator('[data-crab-layer="nocup"]')).toHaveAttribute('opacity', '1');
    await expect(crabActor.locator('[data-crab-layer="cup"]')).toHaveAttribute('opacity', '0');
    const outTransform = (await crabActor.getAttribute('transform')) ?? '';
    expect(outTransform).toContain('scale(1, 1)');
    expect(outTransform).not.toContain('rotate(');

    // Finishes outbound and WAITS VISIBLY at destination (no return data yet, still cup-less & stationary)
    await expect(crabActor).toHaveAttribute('data-run-phase', 'waiting', { timeout: 6500 });
    await expect(crabActor).toHaveAttribute('data-waiting-station', 'node:日本 02');
    await expect(crabActor).toHaveAttribute('opacity', '1.000');
    await expect(crabActor).toHaveAttribute('data-crab-cup', 'false');
    await expect(crabActor).toHaveAttribute('data-crab-pose', 'idle');
    await expect(crabActor.locator('[data-crab-layer="nocup"]')).toHaveAttribute('opacity', '1');
    await expect(crabActor.locator('[data-crab-layer="cup"]')).toHaveAttribute('opacity', '0');
    const waitCrabTransform1 = (await crabActor.getAttribute('transform')) ?? '';
    expect(waitCrabTransform1).toContain('scale(1, 1)');
    expect(waitCrabTransform1).not.toContain('rotate(');
    const jpCard = stage.locator('[data-stage-card="node"][data-stage-card-id="node:日本 02"]');
    const jpCardBox = await jpCard.boundingBox();
    const waitCrabBox = await crabActor.locator('[data-crab-layer="nocup"]').boundingBox();
    expect(jpCardBox && waitCrabBox).toBeTruthy();
    expect(waitCrabBox!.width).toBeGreaterThan(10);
    expect(waitCrabBox!.x).toBeLessThan(jpCardBox!.x);

    await page.waitForTimeout(450);
    await expect(crabActor).toHaveAttribute('data-run-phase', 'waiting');
    await expect(crabActor).toHaveAttribute('opacity', '1.000');
    await expect(crabActor).toHaveAttribute('data-crab-cup', 'false');
    await expect(crabActor).toHaveAttribute('data-crab-pose', 'idle');
    const waitCrabTransform2 = (await crabActor.getAttribute('transform')) ?? '';
    expect(waitCrabTransform2).toBe(waitCrabTransform1);

    // Return data arrives -> immediately starts RETURNING from the waiting spot along the exact same route WITH teacup (mirrored front-3/4)
    await pushConnections([
      existingYt,
      existingIg,
      { ...crabFlow, bytesDown: 8192, throughputDownBps: 8192, throughputUpBps: 0 },
    ]);
    await expect(crabActor).toHaveAttribute('data-run-phase', 'returning');
    await expect(crabActor).toHaveAttribute('data-trip-count', '1');
    await page.waitForTimeout(420);
    await expect(crabActor).toHaveAttribute('data-crab-cup', 'true');
    await expect(crabActor.locator('[data-crab-layer="cup"]')).toHaveAttribute('opacity', '1');
    await expect(crabActor.locator('[data-crab-layer="nocup"]')).toHaveAttribute('opacity', '0');
    const retTransform = (await crabActor.getAttribute('transform')) ?? '';
    expect(retTransform).toContain('scale(-1, 1)');
    expect(retTransform).not.toContain('rotate(');

    // Return completes while still transferring -> launches Trip 2 outbound along the exact same route WITHOUT teacup (no jump, upright)
    await expect(crabActor).toHaveAttribute('data-trip-count', '2', { timeout: 6500 });
    await expect(crabActor).toHaveAttribute('data-run-phase', 'outbound');
    await expect(crabActor).toHaveAttribute('data-route-stations', 'proc:instagram|rule:流媒体|node:日本 02');
    await page.waitForTimeout(420);
    await expect(crabActor).toHaveAttribute('data-crab-cup', 'false');
    await expect(crabActor.locator('[data-crab-layer="nocup"]')).toHaveAttribute('opacity', '1');
    await expect(crabActor.locator('[data-crab-layer="cup"]')).toHaveAttribute('opacity', '0');
    const trip2OutTransform = (await crabActor.getAttribute('transform')) ?? '';
    expect(trip2OutTransform).toContain('scale(1, 1)');
    expect(trip2OutTransform).not.toContain('rotate(');

    // Mid-outbound on Trip 2, new download data arrives -> finishes outbound without U-turning, then returns WITH teacup
    await pushConnections([
      existingYt,
      existingIg,
      { ...crabFlow, bytesDown: 16_384, throughputDownBps: 120_000, throughputUpBps: 0 },
    ]);
    await expect(crabActor).toHaveAttribute('data-return-ready', 'true');
    await expect(crabActor).toHaveAttribute('data-run-phase', 'outbound');
    await expect(crabActor).toHaveAttribute('data-run-phase', 'returning', { timeout: 6000 });
    await expect(crabActor).toHaveAttribute('data-crab-cup', 'true');

    // Transfer stops during Trip 2 returning -> finishes returning and departs cleanly without looping again
    await pushConnections([
      existingYt,
      existingIg,
      { ...crabFlow, bytesDown: 16_384, throughputDownBps: 0, throughputUpBps: 0 },
    ]);
    await expect(crabActor).toHaveCount(0, { timeout: 6500 });
    await expect(stage).toHaveAttribute('data-active-dog-count', '0');

    // 3. Closing a waiting connection without return data removes the waiting crab cleanly without faking a return
    const closedCrabFlow = {
      flowId: 'live-crab-closed-2',
      targetHost: 'youtube.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '香港 01',
      policyTag: '流媒体',
      processName: 'YouTube',
      bytesDown: 0,
      bytesUp: 320,
      throughputDownBps: 0,
      startedAtUnixMs: Date.now(),
      durationMs: 100,
    };
    await pushConnections([existingYt, existingIg, closedCrabFlow]);
    const closedActor = stage.locator('[data-dog-actor][data-flow-id="live-crab-closed-2"]');
    await expect(closedActor).toHaveAttribute('data-run-phase', 'waiting', { timeout: 6500 });
    await expect(closedActor).toHaveAttribute('opacity', '1.000');
    await expect(closedActor).toHaveAttribute('data-crab-cup', 'false');
    await pushConnections([existingYt, existingIg]);
    await expect(closedActor).toHaveCount(0, { timeout: 1000 });
    await expect(stage).toHaveAttribute('data-active-dog-count', '0');
  });

  test('ConnectionDogStage locks per-trip speed & gait at departure across outbound and return, ignores mid-trip speed swings, and re-locks on next trip across all 4 styles (and honors reduced motion)', async ({ page }) => {
    test.setTimeout(75_000);
    const baseTime = Date.now() - 30_000;
    const seedYt = {
      flowId: 'speed-seed-yt',
      targetHost: 'youtube.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '香港 01',
      policyTag: '流媒体',
      processName: 'YouTube',
      bytesDown: 4_000_000,
      bytesUp: 120_000,
      throughputDownBps: 500_000,
      throughputUpBps: 20_000,
      startedAtUnixMs: baseTime,
      durationMs: 30_000,
    };
    const seedChrome = {
      flowId: 'speed-seed-chrome',
      targetHost: 'www.baidu.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: 'direct',
      outboundTag: 'direct',
      policyTag: 'direct',
      processName: 'Chrome',
      bytesDown: 180_000,
      bytesUp: 12_000,
      throughputDownBps: 4_000,
      throughputUpBps: 1_000,
      startedAtUnixMs: baseTime + 2_000,
      durationMs: 28_000,
    };

    const pushConnections = async (items: Array<Record<string, unknown>>) => {
      await page.evaluate(async (nextItems) => {
        (
          window as unknown as {
            __setFixtureConnections: (rows: Array<Record<string, unknown>>) => void;
            __mobileUiPolishFixture: { refreshLiveConnections: () => Promise<void> };
          }
        ).__setFixtureConnections(nextItems);
        await (
          window as unknown as {
            __mobileUiPolishFixture: { refreshLiveConnections: () => Promise<void> };
          }
        ).__mobileUiPolishFixture.refreshLiveConnections();
      }, items);
    };

    await openUiPolishFixture(page, 'connections', {
      connected: true,
      initialConnections: [seedYt, seedChrome],
      dogStyle: 'yellow',
    });

    const stage = page.locator('[data-connections-dog-stage]');
    await expect(stage).toBeVisible();

    // Verify departure speed contrast, strict mid-trip speed lock (outbound + return), and Trip 2 re-lock across all 4 styles
    for (const style of ['yellow', 'black', 'brown', 'crab'] as const) {
      await page.evaluate((nextStyle) => {
        (
          window as unknown as {
            __mobileUiPolishFixture: {
              setConnectionDogStyle: (s: 'yellow' | 'black' | 'brown' | 'crab') => void;
            };
          }
        ).__mobileUiPolishFixture.setConnectionDogStyle(nextStyle);
      }, style);
      await expect(stage).toHaveAttribute('data-dog-style', style);

      const slowFlow = {
        flowId: `speed-slow-${style}`,
        targetHost: 'www.baidu.com',
        targetPort: 443,
        network: 'tcp',
        matchedRule: 'direct',
        outboundTag: 'direct',
        policyTag: 'direct',
        processName: 'Chrome',
        bytesDown: 0,
        bytesUp: 2_048,
        throughputDownBps: 0,
        throughputUpBps: 2_000,
        startedAtUnixMs: Date.now(),
        durationMs: 100,
      };
      const fastFlow = {
        flowId: `speed-fast-${style}`,
        targetHost: 'youtube.com',
        targetPort: 443,
        network: 'tcp',
        matchedRule: '流媒体',
        outboundTag: '香港 01',
        policyTag: '流媒体',
        processName: 'YouTube',
        bytesDown: 0,
        bytesUp: 10_000_000,
        throughputDownBps: 0,
        throughputUpBps: 10_000_000,
        startedAtUnixMs: Date.now() + 5,
        durationMs: 100,
      };

      await pushConnections([seedYt, seedChrome, slowFlow, fastFlow]);
      const slowActor = stage.locator(`[data-dog-actor][data-flow-id="speed-slow-${style}"]`);
      const fastActor = stage.locator(`[data-dog-actor][data-flow-id="speed-fast-${style}"]`);
      await expect(slowActor).toHaveCount(1);
      await expect(fastActor).toHaveCount(1);

      // Sample at ~320ms while both run across wire 1: fast actor leads far ahead with much higher locked speed & gait cadence
      await page.waitForTimeout(320);
      const slowLockedSpeedAttr = await slowActor.getAttribute('data-speed-multiplier');
      const slowLockedSegAttr = await slowActor.getAttribute('data-segment-duration-ms');
      const fastLockedSpeedAttr = await fastActor.getAttribute('data-speed-multiplier');
      const fastLockedSegAttr = await fastActor.getAttribute('data-segment-duration-ms');
      const slowSpeed = Number(slowLockedSpeedAttr);
      const fastSpeed = Number(fastLockedSpeedAttr);
      const slowSegMs = Number(slowLockedSegAttr);
      const fastSegMs = Number(fastLockedSegAttr);
      const slowProg = Number(await slowActor.getAttribute('data-leg-progress'));
      const fastProg = Number(await fastActor.getAttribute('data-leg-progress'));
      const slowGait = Number(await slowActor.getAttribute('data-gait-phase'));
      const fastGait = Number(await fastActor.getAttribute('data-gait-phase'));

      expect(fastSpeed).toBeGreaterThan(slowSpeed * 3);
      expect(slowSegMs).toBeGreaterThan(1700);
      expect(fastSegMs).toBeLessThan(620);
      expect(fastProg).toBeGreaterThan(slowProg * 2.5);
      expect(fastGait).toBeGreaterThan(slowGait * 2.5);

      // Fast actor finishes 2-segment outbound (~1073ms) and waits visibly while slow actor (~3872ms) is still outbound!
      await expect(fastActor).toHaveAttribute('data-run-phase', 'waiting', { timeout: 1800 });
      await expect(slowActor).toHaveAttribute('data-run-phase', 'outbound');

      // Mid-outbound extreme speed swing on slowActor (2 KB/s -> 15 MB/s -> 500 B/s):
      // speed & segment duration MUST stay strictly locked, progress MUST stay monotonic without jumping or speeding up
      const progressSamples: number[] = [];
      const speedSamples: string[] = [];
      const segSamples: string[] = [];
      await pushConnections([
        seedYt,
        seedChrome,
        { ...slowFlow, throughputUpBps: 15_000_000 },
        fastFlow,
      ]);
      for (let i = 0; i < 4; i += 1) {
        progressSamples.push(Number(await slowActor.getAttribute('data-leg-progress')));
        speedSamples.push((await slowActor.getAttribute('data-speed-multiplier')) ?? '');
        segSamples.push((await slowActor.getAttribute('data-segment-duration-ms')) ?? '');
        await page.waitForTimeout(45);
      }
      await pushConnections([
        seedYt,
        seedChrome,
        { ...slowFlow, throughputUpBps: 500 },
        fastFlow,
      ]);
      for (let i = 0; i < 4; i += 1) {
        const phase = await slowActor.getAttribute('data-run-phase');
        if (phase !== 'outbound') break;
        progressSamples.push(Number(await slowActor.getAttribute('data-leg-progress')));
        speedSamples.push((await slowActor.getAttribute('data-speed-multiplier')) ?? '');
        segSamples.push((await slowActor.getAttribute('data-segment-duration-ms')) ?? '');
        await page.waitForTimeout(45);
      }
      for (let i = 1; i < progressSamples.length; i += 1) {
        expect(progressSamples[i]).toBeGreaterThanOrEqual(progressSamples[i - 1]);
        expect(progressSamples[i] - progressSamples[i - 1]).toBeLessThan(0.08);
      }
      for (const s of speedSamples) expect(s).toBe(slowLockedSpeedAttr);
      for (const seg of segSamples) expect(seg).toBe(slowLockedSegAttr);

      // Slow actor finishes outbound at locked slow speed and enters 'waiting'
      await expect(slowActor).toHaveAttribute('data-run-phase', 'waiting', { timeout: 4500 });
      await expect(slowActor).toHaveAttribute('data-speed-multiplier', slowLockedSpeedAttr!);

      // Return data arrives at opposite speeds (slowActor gets 20 MB/s, fastActor gets 1 KB/s):
      // BOTH must return at their own Trip 1 locked starting speeds!
      await pushConnections([
        seedYt,
        seedChrome,
        { ...slowFlow, bytesDown: 4_000_000, throughputDownBps: 20_000_000, throughputUpBps: 0 },
        { ...fastFlow, bytesDown: 4_096, throughputDownBps: 1_000, throughputUpBps: 0 },
      ]);
      await expect(slowActor).toHaveAttribute('data-run-phase', 'returning');
      await expect(fastActor).toHaveAttribute('data-run-phase', 'returning');
      await expect(slowActor).toHaveAttribute('data-speed-multiplier', slowLockedSpeedAttr!);
      await expect(slowActor).toHaveAttribute('data-segment-duration-ms', slowLockedSegAttr!);
      await expect(fastActor).toHaveAttribute('data-speed-multiplier', fastLockedSpeedAttr!);
      await expect(fastActor).toHaveAttribute('data-segment-duration-ms', fastLockedSegAttr!);

      // Fast actor finishes Trip 1 return quickly (~1073ms) and starts Trip 2 locked at its now-slow 1 KB/s rate!
      await expect(fastActor).toHaveAttribute('data-trip-count', '2', { timeout: 2200 });
      await expect(fastActor).toHaveAttribute('data-run-phase', 'outbound');
      const fastTrip2Speed = Number(await fastActor.getAttribute('data-speed-multiplier'));
      const fastTrip2SegMs = Number(await fastActor.getAttribute('data-segment-duration-ms'));
      expect(fastTrip2Speed).toBeLessThan(0.7);
      expect(fastTrip2SegMs).toBeGreaterThan(1800);

      // Slow actor is still returning at its locked slow speed until Trip 1 finishes, then starts Trip 2 locked at 20 MB/s!
      await expect(slowActor).toHaveAttribute('data-trip-count', '1');
      await expect(slowActor).toHaveAttribute('data-speed-multiplier', slowLockedSpeedAttr!);
      await expect(slowActor).toHaveAttribute('data-trip-count', '2', { timeout: 4500 });
      await expect(slowActor).toHaveAttribute('data-run-phase', 'outbound');
      const slowTrip2Speed = Number(await slowActor.getAttribute('data-speed-multiplier'));
      const slowTrip2SegMs = Number(await slowActor.getAttribute('data-segment-duration-ms'));
      expect(slowTrip2Speed).toBeGreaterThan(2.2);
      expect(slowTrip2SegMs).toBeLessThan(560);

      // Clean up both flows cleanly
      await pushConnections([seedYt, seedChrome]);
      await expect(stage.locator('[data-dog-actor]')).toHaveCount(0, { timeout: 5500 });
    }

    // Reduced motion keeps fixed calm timing (650ms/leg) even for a 50 MB/s connection
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const rmFlow = {
      flowId: 'speed-reduced-motion-1',
      targetHost: 'youtube.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '香港 01',
      policyTag: '流媒体',
      processName: 'YouTube',
      bytesDown: 0,
      bytesUp: 50_000_000,
      throughputDownBps: 0,
      throughputUpBps: 50_000_000,
      startedAtUnixMs: Date.now(),
      durationMs: 50,
    };
    await pushConnections([seedYt, seedChrome, rmFlow]);
    const rmActor = stage.locator('[data-dog-actor][data-flow-id="speed-reduced-motion-1"]');
    await expect(rmActor).toHaveCount(1);
    await expect(rmActor).toHaveAttribute('data-speed-multiplier', '1.000');
    await expect(rmActor).toHaveAttribute('data-segment-duration-ms', '650');
    await expect(rmActor).toHaveAttribute('data-gait-phase', '0.000');
    await expect(rmActor).toHaveAttribute('data-run-phase', 'waiting', { timeout: 1500 });
    await pushConnections([seedYt, seedChrome]);
    await expect(rmActor).toHaveCount(0, { timeout: 1000 });
  });
});
