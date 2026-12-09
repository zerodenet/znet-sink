import { test, expect, type Page } from '@playwright/test';

interface PolishFixtureCall {
  command: string;
  args?: Record<string, unknown>;
}

async function openUiPolishFixture(
  page: Page,
  view: 'add-sheet' | 'nodes' | 'connections' | 'settings' | 'tun' | 'advanced' | 'connection-animation-settings' | 'client-update' | 'bottom-nav',
  options?: {
    dualStackOverride?: boolean;
    sniff?: boolean;
    sniffOverrideDestination?: boolean;
    connected?: boolean;
    initialConnections?: Array<Record<string, unknown>>;
    dogStyle?: 'yellow' | 'black' | 'brown' | 'crab';
    appVersion?: string;
    coreVersion?: string;
    kernelReleaseVersion?: string;
    holdInitialKernelCatalog?: boolean;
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
    appVersion?: string;
    coreVersion?: string;
    kernelReleaseVersion?: string;
    holdInitialKernelCatalog?: boolean;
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
        __holdNextKernelCatalog?: () => void;
        __resolveHeldKernelCatalog?: () => void;
        __holdNextClientCatalog?: () => void;
        __resolveHeldClientCatalog?: () => void;
        __TAURI_EVENT_PLUGIN_INTERNALS__?: { unregisterListener: (event: string, id: number) => void };
      }
    ).__setFixtureConnections = (rows) => {
      liveConnections = rows.map((item) => ({ ...item }));
    };
    let holdNextKernelCatalog = Boolean(opts.holdInitialKernelCatalog);
    let resolveHeldKernelCatalog: (() => void) | null = null;
    let rejectHeldKernelCatalog: ((reason?: unknown) => void) | null = null;
    let savedPreferences = { clientAutoCheck: false, clientChannel: 'stable', kernelChannel: 'stable' };
    let savedPrefRevision = 1;
    let savedPrefOperation: Record<string, unknown> | null = null;
    let holdNextClientCatalog = false;
    let resolveHeldClientCatalog: (() => void) | null = null;
    const kernelVersion = opts.kernelReleaseVersion ?? '0.0.1';
    const kernelTag = kernelVersion.startsWith('v') ? kernelVersion : `v${kernelVersion}`;
    const appVersion = opts.appVersion ?? '0.0.3-dev.202610131010';
    const coreVersion = opts.coreVersion ?? '0.0.3-fixture';
    let callbackId = 0;
    (
      window as unknown as {
        __holdNextKernelCatalog: () => void;
        __resolveHeldKernelCatalog: () => void;
        __rejectHeldKernelCatalog: () => void;
        __holdNextClientCatalog: () => void;
        __resolveHeldClientCatalog: () => void;
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: (event: string, id: number) => void };
      }
    ).__holdNextKernelCatalog = () => {
      holdNextKernelCatalog = true;
    };
    (
      window as unknown as { __resolveHeldKernelCatalog: () => void }
    ).__resolveHeldKernelCatalog = () => {
      const fn = resolveHeldKernelCatalog;
      resolveHeldKernelCatalog = null;
      rejectHeldKernelCatalog = null;
      fn?.();
    };
    (
      window as unknown as { __rejectHeldKernelCatalog: () => void }
    ).__rejectHeldKernelCatalog = () => {
      const fn = rejectHeldKernelCatalog;
      resolveHeldKernelCatalog = null;
      rejectHeldKernelCatalog = null;
      fn?.(new Error('fixture kernel catalog error'));
    };
    (
      window as unknown as { __holdNextClientCatalog: () => void }
    ).__holdNextClientCatalog = () => {
      holdNextClientCatalog = true;
    };
    (
      window as unknown as { __resolveHeldClientCatalog: () => void }
    ).__resolveHeldClientCatalog = () => {
      const fn = resolveHeldClientCatalog;
      resolveHeldClientCatalog = null;
      fn?.();
    };
    (
      window as unknown as {
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: (event: string, id: number) => void };
      }
    ).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: () => {},
    };
    (
      window as unknown as {
        __TAURI_INTERNALS__: {
          transformCallback: (cb: (event: unknown) => void) => number;
          invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
        };
      }
    ).__TAURI_INTERNALS__ = {
      transformCallback: () => ++callbackId,
      invoke: async (command, args) => {
        calls.push({ command, args });
        switch (command) {
          case 'plugin:app|version':
            return appVersion;
          case 'plugin:event|listen':
            return 1;
          case 'plugin:event|unlisten':
            return null;
          case 'mobile_app_update_status':
            return {
              state: 'idle',
              operationId: null,
              reason: null,
              packageName: 'org.zerodenet.znetsink',
              installedVersion: appVersion,
              installedVersionCode: '1',
              targetVersion: null,
              targetVersionCode: null,
              downloadedBytes: '0',
              sizeBytes: null,
              assetName: null,
              sha256: null,
              installPermission: 'allowed',
              confirmationAvailable: false,
              installerStatus: null,
            };
          case 'mobile_release_preferences':
            return {
              preferences: { ...savedPreferences },
              expectedRevision: String(savedPrefRevision),
              schedulerState: 'native-foreground',
              operation: savedPrefOperation,
            };
          case 'mobile_release_preferences_save': {
            const nextPrefs = (args?.preferences as typeof savedPreferences) ?? savedPreferences;
            const operationId = String(args?.operationId ?? '00000000000000000000000000000001');
            const expectedRevision = String(args?.expectedRevision ?? String(savedPrefRevision));
            const beforeEpoch = String(savedPrefRevision);
            savedPrefRevision += 1;
            const afterEpoch = String(savedPrefRevision);
            savedPreferences = { ...nextPrefs };
            savedPrefOperation = {
              operationId,
              expectedRevision,
              preferences: { ...savedPreferences },
              state: 'saved-awaiting-confirm',
              acknowledged: false,
              reviewBinding: `binding-${operationId}`,
              reason: null,
              receipt: { ownerOperation: operationId, beforeEpoch, afterEpoch },
            };
            return {
              preferences: { ...savedPreferences },
              expectedRevision: String(savedPrefRevision),
              schedulerState: 'native-foreground',
              operation: savedPrefOperation,
            };
          }
          case 'mobile_release_preferences_confirm': {
            if (savedPrefOperation) {
              savedPrefOperation = {
                ...savedPrefOperation,
                state: 'confirmed',
                acknowledged: true,
              };
            }
            return {
              preferences: { ...savedPreferences },
              expectedRevision: String(savedPrefRevision),
              schedulerState: 'native-foreground',
              operation: savedPrefOperation,
            };
          }
          case 'mobile_release_schedule':
            return {
              hostSessionId: 'host-1',
              revision: '1',
              foreground: true,
              checking: false,
              enabled: false,
              clientChannel: 'stable',
              lastAttemptedAtUnixMs: null,
              lastSuccessAtUnixMs: null,
              nextDueAtUnixMs: null,
              retryAtUnixMs: null,
              outcome: 'disabled',
              reason: '自动检查已关闭。',
              storageError: false,
              cachedCatalog: null,
              cacheCurrent: false,
              preferenceOperation: null,
              foregroundScheduling: 'native-lifecycle',
              backgroundScheduling: 'not-adapted',
            };
          case 'mobile_release_catalog': {
            const source = (args?.source as string) ?? 'kernel';
            const channel = (args?.channel as string) ?? 'stable';
            const result = {
              source,
              channel,
              platform: 'android',
              checkedAtUnixMs: '1788697000000',
              catalogLimit: 30,
              requestId: `req-${source}-${channel}`,
              responseStatus: 200,
              reusedValidatedCache: false,
              targetStatus: source === 'kernel' ? 'bundled-via-client' : 'android-system-installer',
              targetReason: '',
              releases:
                source === 'kernel'
                  ? [
                      {
                        tagName: kernelTag,
                        version: kernelVersion,
                        channel,
                        kernelChannel: channel === 'stable' ? 'stable' : channel === 'preview' ? 'beta' : 'nightly',
                        publishedAt: null,
                        notes: null,
                        notesTruncated: false,
                        releaseUrl: `https://github.com/zerodenet/core/releases/tag/${kernelTag}`,
                      },
                    ]
                  : [],
            };
            if (source === 'kernel' && holdNextKernelCatalog) {
              holdNextKernelCatalog = false;
              return new Promise((resolve, reject) => {
                resolveHeldKernelCatalog = () => resolve(result);
                rejectHeldKernelCatalog = (reason?: unknown) => reject(reason);
              });
            }
            if (source === 'client' && holdNextClientCatalog) {
              holdNextClientCatalog = false;
              return new Promise((resolve) => {
                resolveHeldClientCatalog = () => resolve(result);
              });
            }
            return result;
          }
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
              health: { healthy: connected, engine_version: coreVersion, outbound_devices: [] },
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
              health: { healthy: connected, engine_version: coreVersion, outbound_devices: [] },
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

    // 1b. Non-chained node cards must not render a bottom horizontal bar, while keeping badge, label, count, and vertical centering
    const nodeCards = stage.locator('[data-stage-card="node"]');
    await expect(nodeCards).toHaveCount(2);
    const nodeBarAudit = await nodeCards.evaluateAll((cards) =>
      cards.map((card) => {
        const cardRect = card.getBoundingClientRect();
        const children = Array.from(card.children);
        const textWrap = children[1] as HTMLElement | undefined;
        const textWrapRect = textWrap?.getBoundingClientRect();
        const nestedSpans = Array.from(card.querySelectorAll('span')).map((el) => {
          const rect = el.getBoundingClientRect();
          return {
            text: (el.textContent ?? '').trim(),
            height: rect.height,
            width: rect.width,
            className: el.className,
          };
        });
        const barLikeSpans = nestedSpans.filter(
          (item) => item.text === '' && item.height > 0 && item.height <= 6 && item.width >= 10,
        );
        return {
          text: (card.textContent ?? '').trim(),
          childCount: textWrap ? textWrap.children.length : 0,
          barLikeCount: barLikeSpans.length,
          verticalCenterDeltaPx: textWrapRect
            ? Math.abs(
                textWrapRect.top + textWrapRect.height / 2 - (cardRect.top + cardRect.height / 2),
              )
            : 999,
        };
      }),
    );
    for (const item of nodeBarAudit) {
      expect(item.text).toContain('个连接');
      expect(item.childCount).toBe(2);
      expect(item.barLikeCount).toBe(0);
      expect(item.verticalCenterDeltaPx).toBeLessThanOrEqual(1.5);
    }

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

  test('ClientUpdateView kernel latest-version refresh only animates after explicit button click (never on auto-checks)', async ({ page }) => {
    const getKernelCatalogCallCount = async () =>
      page.evaluate(() => {
        const calls = (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls;
        return calls.filter(
          (c) => c.command === 'mobile_release_catalog' && c.args?.source === 'kernel',
        ).length;
      });

    const auditIconStatic = async (refreshBtn: ReturnType<Page['getByRole']>) => {
      const samples = [];
      for (let i = 0; i < 4; i += 1) {
        samples.push(
          await refreshBtn.evaluate((btn) => {
            const svg = btn.querySelector('svg[data-icon="nodes-intake"]') as SVGSVGElement;
            return ['node-left', 'node-center', 'node-right', 'arrow', 'tray'].map((name) => {
              const el = svg.querySelector(`[data-part="${name}"]`) as SVGElement;
              return { name, transform: getComputedStyle(el).transform, opacity: getComputedStyle(el).opacity };
            });
          }),
        );
        await page.waitForTimeout(80);
      }
      for (const sample of samples) {
        for (const part of sample) {
          expect(part.transform).toBe('none');
          expect(part.opacity).toBe('1');
        }
      }
    };

    // 1. Page open auto-check in flight: icon MUST remain static Scheme B and button MUST remain enabled (clickable)
    await openUiPolishFixture(page, 'client-update', {
      appVersion: '0.0.3-dev.202610131010',
      coreVersion: '0.0.3-dev.202612070823',
      kernelReleaseVersion: '0.0.1',
      holdInitialKernelCatalog: true,
    });

    await expect(page.getByText('获取中…', { exact: true })).toBeVisible();
    expect(await getKernelCatalogCallCount()).toBe(1);

    const refreshBtn = page.getByRole('button', { name: '刷新最新内核版本', exact: true });
    await expect(refreshBtn).toBeVisible();
    await expect(refreshBtn).toBeEnabled();

    const icon = refreshBtn.locator('svg[data-icon="nodes-intake"]');
    await expect(icon).toHaveCount(1);
    await expect(icon).toHaveAttribute('data-animating', 'false');
    await expect(icon).not.toHaveClass(/is-checking/);
    await expect(refreshBtn.locator('.animate-spin')).toHaveCount(0);
    await auditIconStatic(refreshBtn);

    // Resting geometry & exact Scheme B blue / light-blue palette during auto-check
    const restAudit = await refreshBtn.evaluate((btn) => {
      const svg = btn.querySelector('svg[data-icon="nodes-intake"]') as SVGSVGElement;
      const versionEl = btn.previousElementSibling as HTMLElement;
      const svgRect = svg.getBoundingClientRect();
      const verRect = versionEl.getBoundingClientRect();
      const btnRect = btn.getBoundingClientRect();
      const left = svg.querySelector('[data-part="node-left"]') as SVGCircleElement;
      const center = svg.querySelector('[data-part="node-center"]') as SVGCircleElement;
      const right = svg.querySelector('[data-part="node-right"]') as SVGCircleElement;
      const arrowPaths = Array.from(svg.querySelectorAll('[data-part="arrow"] path'));
      const trayPaths = Array.from(svg.querySelectorAll('[data-part="tray"] path'));
      return {
        svgWidth: svgRect.width,
        svgHeight: svgRect.height,
        verticalCenterDeltaPx: Math.abs(
          svgRect.top + svgRect.height / 2 - (verRect.top + verRect.height / 2),
        ),
        leftOfIconGapPx: svgRect.left - verRect.right,
        insideButton:
          svgRect.left >= btnRect.left &&
          svgRect.right <= btnRect.right &&
          svgRect.top >= btnRect.top &&
          svgRect.bottom <= btnRect.bottom,
        leftFill: getComputedStyle(left).fill,
        centerFill: getComputedStyle(center).fill,
        rightFill: getComputedStyle(right).fill,
        arrowStroke: getComputedStyle(arrowPaths[0]).stroke,
        trayStroke: getComputedStyle(trayPaths[0]).stroke,
        trayFill: getComputedStyle(trayPaths[1]).fill,
        svgTransform: getComputedStyle(svg).transform,
        trayTransform: getComputedStyle(svg.querySelector('[data-part="tray"]')!).transform,
      };
    });

    expect(restAudit.svgWidth).toBeGreaterThanOrEqual(16);
    expect(restAudit.svgWidth).toBeLessThanOrEqual(18);
    expect(restAudit.svgHeight).toBeGreaterThanOrEqual(16);
    expect(restAudit.svgHeight).toBeLessThanOrEqual(18);
    expect(restAudit.verticalCenterDeltaPx).toBeLessThanOrEqual(1.5);
    expect(restAudit.leftOfIconGapPx).toBeGreaterThan(4);
    expect(restAudit.insideButton).toBe(true);
    expect(restAudit.leftFill).toBe('rgb(185, 210, 255)');
    expect(restAudit.centerFill).toBe('rgb(126, 174, 255)');
    expect(restAudit.rightFill).toBe('rgb(185, 210, 255)');
    expect(restAudit.arrowStroke).toBe('rgb(10, 102, 255)');
    expect(restAudit.trayStroke).toBe('rgb(10, 102, 255)');
    expect(restAudit.trayFill).toBe('rgb(215, 230, 255)');
    expect(restAudit.svgTransform).toBe('none');
    expect(restAudit.trayTransform).toBe('none');

    // Check 操作 -> 检查更新 row uses Kubai line sync icon (not nodes-intake, not RotateCw)
    const checkClientBtn = page.getByRole('button', { name: '检查更新', exact: true });
    await expect(checkClientBtn.locator('svg[data-icon="nodes-intake"]')).toHaveCount(0);
    await expect(checkClientBtn.locator('svg.lucide-rotate-cw')).toHaveCount(0);
    await expect(checkClientBtn.locator('svg[data-icon="kubai-sync"]')).toHaveCount(1);

    // 2. Clicking the button WHILE auto-check is already in flight starts animation immediately WITHOUT firing a second request
    await refreshBtn.click();
    expect(await getKernelCatalogCallCount()).toBe(1);
    await expect(refreshBtn).toBeDisabled();
    await expect(icon).toHaveAttribute('data-animating', 'true');
    await expect(icon).toHaveClass(/is-checking/);
    await expect(refreshBtn.locator('.animate-spin')).toHaveCount(0);

    const parseMatrix = (transform: string) => {
      if (!transform || transform === 'none') return { a: 1, b: 0, c: 0, d: 1, tx: 0, ty: 0 };
      const m = transform.match(/matrix\(([^)]+)\)/);
      if (!m) return { a: 1, b: 0, c: 0, d: 1, tx: 0, ty: 0 };
      const [a, b, c, d, tx, ty] = m[1].split(',').map((v) => Number(v.trim()));
      return { a, b, c, d, tx, ty };
    };

    const verifyIntakeAnimation = async () => {
      const samples: Array<{
        btnOpacity: string;
        svgTransform: string;
        trayTransform: string;
        trayRect: { x: number; y: number; width: number; height: number };
        btnRect: { left: number; right: number; top: number; bottom: number };
        svgRect: { left: number; right: number; top: number; bottom: number };
        parts: Record<string, { transform: string; opacity: string }>;
      }> = [];

      for (let i = 0; i < 16; i += 1) {
        const sample = await refreshBtn.evaluate((btn) => {
          const svg = btn.querySelector('svg[data-icon="nodes-intake"]') as SVGSVGElement;
          const tray = svg.querySelector('[data-part="tray"]') as SVGGElement;
          const trayBox = tray.getBoundingClientRect();
          const btnBox = btn.getBoundingClientRect();
          const svgBox = svg.getBoundingClientRect();
          const partNames = ['node-left', 'node-center', 'node-right', 'arrow'] as const;
          const parts: Record<string, { transform: string; opacity: string }> = {};
          for (const name of partNames) {
            const el = svg.querySelector(`[data-part="${name}"]`) as SVGElement;
            const st = getComputedStyle(el);
            parts[name] = { transform: st.transform, opacity: st.opacity };
          }
          return {
            btnOpacity: getComputedStyle(btn).opacity,
            svgTransform: getComputedStyle(svg).transform,
            trayTransform: getComputedStyle(tray).transform,
            trayRect: { x: trayBox.x, y: trayBox.y, width: trayBox.width, height: trayBox.height },
            btnRect: { left: btnBox.left, right: btnBox.right, top: btnBox.top, bottom: btnBox.bottom },
            svgRect: { left: svgBox.left, right: svgBox.right, top: svgBox.top, bottom: svgBox.bottom },
            parts,
          };
        });
        samples.push(sample);
        await page.waitForTimeout(85);
      }

      const firstTray = samples[0].trayRect;
      const maxTy: Record<string, number> = { 'node-left': 0, 'node-center': 0, 'node-right': 0, arrow: 0 };
      for (const s of samples) {
        expect(s.btnOpacity).toBe('1');
        expect(s.svgTransform).toBe('none');
        expect(s.trayTransform).toBe('none');
        expect(Math.abs(s.trayRect.x - firstTray.x)).toBeLessThanOrEqual(0.2);
        expect(Math.abs(s.trayRect.y - firstTray.y)).toBeLessThanOrEqual(0.2);
        expect(s.svgRect.left).toBeGreaterThanOrEqual(s.btnRect.left);
        expect(s.svgRect.right).toBeLessThanOrEqual(s.btnRect.right);
        expect(s.svgRect.top).toBeGreaterThanOrEqual(s.btnRect.top);
        expect(s.svgRect.bottom).toBeLessThanOrEqual(s.btnRect.bottom);
        for (const name of ['node-left', 'node-center', 'node-right', 'arrow'] as const) {
          const mat = parseMatrix(s.parts[name].transform);
          // No rotation or vertical/horizontal flip
          expect(Math.abs(mat.b)).toBeLessThanOrEqual(0.001);
          expect(Math.abs(mat.c)).toBeLessThanOrEqual(0.001);
          expect(mat.a).toBeGreaterThan(0);
          expect(mat.d).toBeGreaterThan(0);
          if (mat.ty > maxTy[name]) maxTy[name] = mat.ty;
        }
      }
      expect(maxTy['arrow']).toBeGreaterThan(3);
      expect(maxTy['node-center']).toBeGreaterThan(5);
      expect(maxTy['node-left']).toBeGreaterThan(4);
      expect(maxTy['node-right']).toBeGreaterThan(4);
    };

    await verifyIntakeAnimation();

    // Resolve the in-flight check -> returns cleanly to idle Scheme B icon and clears user-clicked state
    await page.evaluate(() => {
      (window as unknown as { __resolveHeldKernelCatalog: () => void }).__resolveHeldKernelCatalog();
    });
    await expect(page.getByText('v0.0.1', { exact: true })).toBeVisible();
    await expect(refreshBtn).toBeEnabled();
    await expect(icon).toHaveAttribute('data-animating', 'false');
    await expect(icon).not.toHaveClass(/is-checking/);
    await auditIconStatic(refreshBtn);

    // 3. Explicit click from idle -> starts a fresh check, plays downward intake animation, then returns to static
    await page.evaluate(() => {
      (window as unknown as { __holdNextKernelCatalog: () => void }).__holdNextKernelCatalog();
    });
    await refreshBtn.click();
    expect(await getKernelCatalogCallCount()).toBe(2);
    await expect(refreshBtn).toBeDisabled();
    await expect(icon).toHaveAttribute('data-animating', 'true');
    await verifyIntakeAnimation();

    await page.evaluate(() => {
      (window as unknown as { __resolveHeldKernelCatalog: () => void }).__resolveHeldKernelCatalog();
    });
    await expect(refreshBtn).toBeEnabled();
    await expect(icon).toHaveAttribute('data-animating', 'false');
    await auditIconStatic(refreshBtn);

    // 4. Subsequent auto-check from opening 切换版本 (after switching channel resets kernelCatalog) MUST NOT animate
    const channelTrigger = page.getByRole('button', { name: '更新渠道', exact: true });
    await channelTrigger.click();
    await page.getByRole('option', { name: '测试版', exact: true }).click();
    await expect(page.getByText('暂无', { exact: true })).toBeVisible();

    await page.evaluate(() => {
      (window as unknown as { __holdNextKernelCatalog: () => void }).__holdNextKernelCatalog();
    });
    const switchVersionTrigger = page.getByRole('button', { name: '切换版本', exact: true });
    await switchVersionTrigger.click();
    expect(await getKernelCatalogCallCount()).toBe(3);
    await expect(page.getByText('获取中…', { exact: true })).toBeVisible();
    await expect(refreshBtn).toBeEnabled();
    await expect(icon).toHaveAttribute('data-animating', 'false');
    await expect(icon).not.toHaveClass(/is-checking/);
    await auditIconStatic(refreshBtn);

    // Resolve the dropdown auto-check with an error so kernelCatalog stays null, then verify clicked-check error also clears animation state
    await page.evaluate(() => {
      (window as unknown as { __rejectHeldKernelCatalog: () => void }).__rejectHeldKernelCatalog();
    });
    await page.keyboard.press('Escape');
    await expect(page.getByText('获取失败', { exact: true })).toBeVisible();
    await expect(refreshBtn).toBeEnabled();
    await expect(icon).toHaveAttribute('data-animating', 'false');
    await auditIconStatic(refreshBtn);

    // 5. Explicit click that ends in error -> animates during check, stops & clears clicked flag on error,
    //    so a subsequent 切换版本 auto-check STILL does not animate
    await page.evaluate(() => {
      (window as unknown as { __holdNextKernelCatalog: () => void }).__holdNextKernelCatalog();
    });
    await refreshBtn.click();
    expect(await getKernelCatalogCallCount()).toBe(4);
    await expect(refreshBtn).toBeDisabled();
    await expect(icon).toHaveAttribute('data-animating', 'true');

    await page.evaluate(() => {
      (window as unknown as { __rejectHeldKernelCatalog: () => void }).__rejectHeldKernelCatalog();
    });
    await expect(refreshBtn).toBeEnabled();
    await expect(icon).toHaveAttribute('data-animating', 'false');
    await expect(icon).not.toHaveClass(/is-checking/);
    await auditIconStatic(refreshBtn);

    await page.evaluate(() => {
      (window as unknown as { __holdNextKernelCatalog: () => void }).__holdNextKernelCatalog();
    });
    await switchVersionTrigger.click();
    expect(await getKernelCatalogCallCount()).toBe(5);
    await expect(page.getByText('获取中…', { exact: true })).toBeVisible();
    await expect(refreshBtn).toBeEnabled();
    await expect(icon).toHaveAttribute('data-animating', 'false');
    await expect(icon).not.toHaveClass(/is-checking/);
    await auditIconStatic(refreshBtn);

    await page.evaluate(() => {
      (window as unknown as { __resolveHeldKernelCatalog: () => void }).__resolveHeldKernelCatalog();
    });
    await page.keyboard.press('Escape');
    await expect(page.getByText('v0.0.1', { exact: true })).toBeVisible();
    await expect(refreshBtn).toBeEnabled();
    await expect(icon).toHaveAttribute('data-animating', 'false');
    await auditIconStatic(refreshBtn);
  });

  test('ClientUpdateView 操作 -> 检查更新 row uses Kubai line sync icon with currentColor and checking-only animate-spin', async ({ page }) => {
    await openUiPolishFixture(page, 'client-update', {
      appVersion: '0.0.3-dev.202610131010',
      coreVersion: '0.0.3-dev.202612070823',
      kernelReleaseVersion: '0.0.1',
    });

    await expect(page.getByText('v0.0.1', { exact: true })).toBeVisible();

    const checkBtn = page.getByRole('button', { name: '检查更新', exact: true });
    await expect(checkBtn).toBeVisible();
    await expect(checkBtn).toBeEnabled();

    const syncIcon = checkBtn.locator('svg[data-icon="kubai-sync"]');
    await expect(syncIcon).toHaveCount(1);
    await expect(checkBtn.locator('svg.lucide-rotate-cw')).toHaveCount(0);
    await expect(checkBtn.locator('svg[data-icon="nodes-intake"]')).toHaveCount(0);
    await expect(syncIcon).not.toHaveClass(/animate-spin/);

    // Verify no automatic client check fired on mount
    const initialClientChecks = await page.evaluate(() => {
      const calls = (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls;
      return calls.filter(
        (call) => call.command === 'mobile_release_catalog' && call.args?.source === 'client',
      ).length;
    });
    expect(initialClientChecks).toBe(0);

    // 1. Resting state geometry, Kubai sync paths, currentColor blue stroke, and stationary transform
    const idleAudit = await checkBtn.evaluate((btn) => {
      const svg = btn.querySelector('svg[data-icon="kubai-sync"]') as SVGSVGElement;
      const label = btn.querySelector('span') as HTMLSpanElement;
      const svgRect = svg.getBoundingClientRect();
      const labelRect = label.getBoundingClientRect();
      const btnRect = btn.getBoundingClientRect();
      const paths = Array.from(svg.querySelectorAll('path'));
      const btnStyle = getComputedStyle(btn);
      const svgStyle = getComputedStyle(svg);
      const pathStyle = getComputedStyle(paths[0]);
      return {
        svgWidth: svgRect.width,
        svgHeight: svgRect.height,
        verticalCenterDeltaPx: Math.abs(
          svgRect.top + svgRect.height / 2 - (labelRect.top + labelRect.height / 2),
        ),
        iconToLabelGapPx: labelRect.left - svgRect.right,
        insideButton:
          svgRect.left >= btnRect.left &&
          svgRect.right <= btnRect.right &&
          svgRect.top >= btnRect.top &&
          svgRect.bottom <= btnRect.bottom,
        strokeAttr: svg.getAttribute('stroke'),
        strokeWidthAttr: svg.getAttribute('stroke-width'),
        pathDs: paths.map((p) => p.getAttribute('d')),
        btnColor: btnStyle.color,
        pathStroke: pathStyle.stroke,
        svgTransform: svgStyle.transform,
        svgAnimationName: svgStyle.animationName,
      };
    });

    expect(idleAudit.svgWidth).toBe(20);
    expect(idleAudit.svgHeight).toBe(20);
    expect(idleAudit.verticalCenterDeltaPx).toBeLessThanOrEqual(1.5);
    expect(idleAudit.iconToLabelGapPx).toBeGreaterThanOrEqual(10);
    expect(idleAudit.iconToLabelGapPx).toBeLessThanOrEqual(14);
    expect(idleAudit.insideButton).toBe(true);
    expect(idleAudit.strokeAttr).toBe('currentColor');
    expect(idleAudit.strokeWidthAttr).toBe('2');
    expect(idleAudit.pathDs).toEqual([
      'M4.279 11.325A7.75 7.75 0 0 1 16.445 5.652',
      'M15.297 2.345L16.445 5.652L13.139 6.8',
      'M19.721 12.675A7.75 7.75 0 0 1 7.555 18.348',
      'M8.703 21.655L7.555 18.348L10.861 17.2',
    ]);
    expect(idleAudit.pathStroke).toBe(idleAudit.btnColor);
    expect(idleAudit.pathStroke).toBe('rgb(0, 102, 214)');
    expect(idleAudit.svgTransform).toBe('none');
    expect(idleAudit.svgAnimationName).toBe('none');

    // Verify icon stays stationary while idle
    await page.waitForTimeout(220);
    const stillIdleTransform = await syncIcon.evaluate((el) => getComputedStyle(el).transform);
    expect(stillIdleTransform).toBe('none');

    // Verify stroke follows theme color via currentColor (dark theme blue, allowing 150ms transition-colors)
    await page.evaluate(() => {
      document.documentElement.dataset.mobileTheme = 'dark';
    });
    await expect
      .poll(() =>
        checkBtn.evaluate((btn) => {
          const path = btn.querySelector('svg[data-icon="kubai-sync"] path') as SVGPathElement;
          return {
            btnColor: getComputedStyle(btn).color,
            pathStroke: getComputedStyle(path).stroke,
          };
        }),
      )
      .toEqual({ btnColor: 'rgb(61, 155, 255)', pathStroke: 'rgb(61, 155, 255)' });
    await page.evaluate(() => {
      delete document.documentElement.dataset.mobileTheme;
    });
    await expect
      .poll(() =>
        checkBtn.evaluate((btn) => {
          const path = btn.querySelector('svg[data-icon="kubai-sync"] path') as SVGPathElement;
          return getComputedStyle(path).stroke;
        }),
      )
      .toBe('rgb(0, 102, 214)');

    // Verify 最新版本 right-side icon remains Scheme B nodes-intake untouched
    const kernelRefreshBtn = page.getByRole('button', { name: '刷新最新内核版本', exact: true });
    await expect(kernelRefreshBtn.locator('svg[data-icon="nodes-intake"]')).toHaveCount(1);
    await expect(kernelRefreshBtn.locator('svg[data-icon="nodes-intake"]')).toHaveAttribute('data-animating', 'false');

    // 2. Click 检查更新 -> enters checking state, spins via animate-spin, and stops on completion
    await page.evaluate(() => {
      (window as unknown as { __holdNextClientCatalog: () => void }).__holdNextClientCatalog();
    });
    await checkBtn.click();

    const checkingBtn = page.getByRole('button', { name: '正在检查更新…', exact: true });
    await expect(checkingBtn).toBeDisabled();
    const checkingIcon = checkingBtn.locator('svg[data-icon="kubai-sync"]');
    await expect(checkingIcon).toHaveClass(/animate-spin/);
    await expect(kernelRefreshBtn.locator('svg[data-icon="nodes-intake"]')).toHaveAttribute('data-animating', 'false');

    const spinAngles: number[] = [];
    let checkingAnimName = '';
    for (let i = 0; i < 6; i += 1) {
      const sample = await checkingIcon.evaluate((svg) => {
        const st = getComputedStyle(svg);
        return { transform: st.transform, animationName: st.animationName };
      });
      checkingAnimName = sample.animationName;
      const m = sample.transform.match(/matrix\(([^)]+)\)/);
      if (m) {
        const [a, b] = m[1].split(',').map((v) => Number(v.trim()));
        spinAngles.push(Math.round((Math.atan2(b, a) * 180) / Math.PI));
      }
      await page.waitForTimeout(110);
    }
    expect(checkingAnimName).toBe('spin');
    expect(new Set(spinAngles).size).toBeGreaterThanOrEqual(3);

    // 3. Complete client check -> stops spinning and restores idle blue sync icon
    await page.evaluate(() => {
      (window as unknown as { __resolveHeldClientCatalog: () => void }).__resolveHeldClientCatalog();
    });
    await expect(checkBtn).toBeEnabled();
    await expect(syncIcon).not.toHaveClass(/animate-spin/);
    const postCheck = await checkBtn.evaluate((btn) => {
      const svg = btn.querySelector('svg[data-icon="kubai-sync"]') as SVGSVGElement;
      const svgStyle = getComputedStyle(svg);
      return {
        transform: svgStyle.transform,
        animationName: svgStyle.animationName,
      };
    });
    expect(postCheck.transform).toBe('none');
    expect(postCheck.animationName).toBe('none');
    await expect
      .poll(() =>
        checkBtn.evaluate((btn) => {
          const path = btn.querySelector('svg[data-icon="kubai-sync"] path') as SVGPathElement;
          return {
            btnColor: getComputedStyle(btn).color,
            pathStroke: getComputedStyle(path).stroke,
          };
        }),
      )
      .toEqual({ btnColor: 'rgb(0, 102, 214)', pathStroke: 'rgb(0, 102, 214)' });
  });

  test('FloatingBottomNav renders 20px icons, 13px/16px labels, 3px gap, unchanged 56px button height, and stable 4-tab geometry', async ({
    page,
  }) => {
    await openUiPolishFixture(page, 'bottom-nav');

    const nav = page.getByRole('navigation', { name: '主导航' });
    await expect(nav).toBeVisible();

    const audit = await nav.evaluate((el) => {
      const navRect = el.getBoundingClientRect();
      const buttons = Array.from(el.querySelectorAll('button'));
      return {
        navWidth: Number(navRect.width.toFixed(2)),
        navHeight: Number(navRect.height.toFixed(2)),
        items: buttons.map((btn) => {
          const btnRect = btn.getBoundingClientRect();
          const btnStyle = getComputedStyle(btn);
          const spans = btn.querySelectorAll(':scope > span');
          const iconWrap = spans[0] as HTMLElement;
          const label = spans[1] as HTMLElement;
          const svg = iconWrap.querySelector('svg') as SVGSVGElement;
          const iconWrapRect = iconWrap.getBoundingClientRect();
          const svgRect = svg.getBoundingClientRect();
          const labelRect = label.getBoundingClientRect();
          const labelStyle = getComputedStyle(label);
          return {
            label: label.textContent?.trim() ?? '',
            active: btn.getAttribute('aria-current') === 'page',
            btnLeft: Number(btnRect.left.toFixed(2)),
            btnWidth: Number(btnRect.width.toFixed(2)),
            btnHeight: Number(btnRect.height.toFixed(2)),
            rowGap: btnStyle.rowGap,
            iconWrapWidth: Number(iconWrapRect.width.toFixed(2)),
            iconWrapHeight: Number(iconWrapRect.height.toFixed(2)),
            svgWidth: Number(svgRect.width.toFixed(2)),
            svgHeight: Number(svgRect.height.toFixed(2)),
            strokeWidth: svg.getAttribute('stroke-width'),
            fontSize: labelStyle.fontSize,
            lineHeight: labelStyle.lineHeight,
            iconToLabelGapPx: Number((labelRect.top - iconWrapRect.bottom).toFixed(2)),
          };
        }),
      };
    });

    expect(audit.navWidth).toBe(390);
    expect(audit.navHeight).toBeGreaterThanOrEqual(56);
    expect(audit.navHeight).toBeLessThanOrEqual(57);
    expect(audit.items.map((item) => item.label)).toEqual(['首页', '节点', '连接', '设置']);
    expect(audit.items[0].active).toBe(true);

    for (const item of audit.items) {
      expect(item.btnHeight).toBe(56);
      expect(item.btnWidth).toBe(93.5);
      expect(item.rowGap).toBe('3px');
      expect(item.iconWrapWidth).toBe(20);
      expect(item.iconWrapHeight).toBe(20);
      expect(item.svgWidth).toBe(20);
      expect(item.svgHeight).toBe(20);
      expect(item.strokeWidth).toBe('1.75');
      expect(item.fontSize).toBe('13px');
      expect(item.lineHeight).toBe('16px');
      expect(item.iconToLabelGapPx).toBe(3);
    }

    expect(audit.items.map((item) => item.btnLeft)).toEqual([8, 101.5, 195, 288.5]);

    await nav.getByRole('button', { name: '节点', exact: true }).click();
    await expect(nav.getByRole('button', { name: '节点', exact: true })).toHaveAttribute('aria-current', 'page');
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

  test('ConnectionDogStage adapts height up to 10 apps, keeps 1:1 unique opaque rule/relay cards, and terminates routes at card edges without through-card lines', async ({ page }) => {
    const baseTime = Date.now() - 20_000;
    const appNames = ['Netflix', 'Instagram', 'Telegram', 'YouTube', 'Spotify', 'Discord', 'WhatsApp', 'GitHub', 'Chrome', 'Firefox'];
    const rules = ['流媒体', '开发', 'AI 服务', '社交', 'direct'];
    const nodes = ['香港 01', '新加坡 03', '美国 04', '日本 02', 'direct'];
    const initial10 = appNames.map((name, i) => {
      const rIdx = Math.floor(i / 2);
      const rule = rules[rIdx];
      const node = rule === 'direct' ? 'direct' : nodes[rIdx];
      return {
        flowId: `init-adapt-${i + 1}`,
        targetHost: `${name.toLowerCase()}.example.net`,
        targetPort: 443,
        network: 'tcp',
        matchedRule: rule,
        outboundTag: node,
        policyTag: rule,
        processName: name,
        bytesDown: 12_000,
        bytesUp: 2_000,
        throughputDownBps: 0,
        throughputUpBps: 0,
        startedAtUnixMs: baseTime + i * 20,
        durationMs: 20_000,
      };
    });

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
      initialConnections: initial10,
      dogStyle: 'yellow',
    });

    const stage = page.locator('[data-connections-dog-stage]');
    await expect(stage).toBeVisible();
    await expect(stage).toHaveAttribute('data-active-dog-count', '0');
    await expect(stage).toHaveAttribute('data-rule-banded', 'false');
    await expect(stage.locator('[data-stage-card="app"]')).toHaveCount(10);
    await expect(stage.locator('[data-stage-card="rule"]')).toHaveCount(5);
    await expect(stage.locator('[data-stage-card="node"]')).toHaveCount(5);

    const staticAudit = await stage.evaluate((el) => {
      const sr = el.getBoundingClientRect();
      const cards = Array.from(el.querySelectorAll('[data-stage-card]')).map((c) => {
        const r = c.getBoundingClientRect();
        return {
          col: c.getAttribute('data-stage-card'),
          id: c.getAttribute('data-stage-card-id') ?? '',
          x: r.left - sr.left,
          y: r.top - sr.top,
          w: r.width,
          h: r.height,
        };
      });
      let overlaps = 0;
      for (let i = 0; i < cards.length; i += 1) {
        for (let j = i + 1; j < cards.length; j += 1) {
          const a = cards[i];
          const b = cards[j];
          if (Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x) > 0.5 &&
              Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y) > 0.5) {
            overlaps += 1;
          }
        }
      }
      const nodeCards = cards.filter((c) => c.col === 'node');
      const distinctNodes = new Set(nodeCards.map((c) => c.id)).size;
      const ruleNodeSpans = Array.from(el.querySelectorAll('path[data-wire-id]'))
        .filter((p) => (p.getAttribute('data-wire-id') ?? '').startsWith('rule:'))
        .map((p) => {
          const path = p as SVGPathElement;
          const len = path.getTotalLength();
          const a = path.getPointAtLength(0);
          const b = path.getPointAtLength(len);
          return Math.abs(b.y - a.y);
        });
      return {
        stageHeight: Math.round(sr.height),
        overlaps,
        nodeCount: nodeCards.length,
        distinctNodes,
        maxRuleNodeSpan: Math.round(Math.max(0, ...ruleNodeSpans)),
        minAppH: Math.min(...cards.filter((c) => c.col === 'app').map((c) => c.h)),
      };
    });
    expect(staticAudit.stageHeight).toBeGreaterThan(400);
    expect(staticAudit.overlaps).toBe(0);
    expect(staticAudit.nodeCount).toBe(5);
    expect(staticAudit.distinctNodes).toBe(5);
    expect(staticAudit.maxRuleNodeSpan).toBeLessThan(120);
    expect(staticAudit.minAppH).toBeGreaterThanOrEqual(33);

    // Push 2 new requests from DIFFERENT apps sharing the EXACT SAME Rule -> Node edge (流媒体 -> 香港 01)
    const liveSharedA = {
      flowId: 'shared-live-a',
      targetHost: 'netflix.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '香港 01',
      policyTag: '流媒体',
      processName: 'Netflix',
      bytesDown: 0,
      bytesUp: 1024,
      throughputDownBps: 0,
      throughputUpBps: 80_000,
      startedAtUnixMs: Date.now(),
      durationMs: 100,
    };
    const liveSharedB = {
      flowId: 'shared-live-b',
      targetHost: 'instagram.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: '流媒体',
      outboundTag: '香港 01',
      policyTag: '流媒体',
      processName: 'Instagram',
      bytesDown: 0,
      bytesUp: 1024,
      throughputDownBps: 0,
      throughputUpBps: 80_000,
      startedAtUnixMs: Date.now() + 10,
      durationMs: 100,
    };

    await pushConnections([...initial10, liveSharedA, liveSharedB]);
    await expect(stage).toHaveAttribute('data-active-dog-count', '2');

    const auditOpaqueAndEdgeOnly = async () =>
      stage.evaluate((el) => {
        const sr = el.getBoundingClientRect();
        const parseAlpha = (bg: string): number => {
          const rgba = bg.match(/rgba\([^,]+,[^,]+,[^,]+,\s*([0-9.]+)\)/i);
          if (rgba) return Number(rgba[1]);
          const rgbSlash = bg.match(/\/\s*([0-9.]+)\s*\)/);
          if (rgbSlash) return Number(rgbSlash[1]);
          return bg === 'transparent' ? 0 : 1;
        };
        const intermediateCards = Array.from(
          el.querySelectorAll('[data-stage-card="rule"], [data-stage-card="relay"]'),
        ).map((c) => {
          const r = c.getBoundingClientRect();
          const st = getComputedStyle(c);
          return {
            col: c.getAttribute('data-stage-card'),
            id: c.getAttribute('data-stage-card-id') ?? '',
            bg: st.backgroundColor,
            alpha: parseAlpha(st.backgroundColor),
            inlineBg: (c as HTMLElement).style.backgroundColor,
            hasTraversedAttr: c.hasAttribute('data-route-traversed'),
            x: r.left - sr.left,
            y: r.top - sr.top,
            w: r.width,
            h: r.height,
          };
        });
        const bridgeCount = el.querySelectorAll(
          '[data-stage-wire="running-bridge"], [data-stage-wire="focused-bridge"]',
        ).length;
        const wirePaths = Array.from(el.querySelectorAll('svg path[data-stage-wire]')) as SVGPathElement[];
        const throughCardWires: string[] = [];
        for (const p of wirePaths) {
          const bb = p.getBBox();
          for (const card of intermediateCards) {
            const crossesX = bb.x < card.x + 4 && bb.x + bb.width > card.x + card.w - 4;
            const overlapsY = bb.y + bb.height > card.y + 2 && bb.y < card.y + card.h - 2;
            if (crossesX && overlapsY) {
              throughCardWires.push(`${p.getAttribute('data-stage-wire')}:${p.getAttribute('data-wire-id') ?? ''}@${card.id}`);
            }
          }
        }
        const running = Array.from(el.querySelectorAll('[data-stage-wire="running"]')).map((w) => ({
          edgeId: w.getAttribute('data-wire-id'),
          routeKey: w.getAttribute('data-route-key'),
          color: w.getAttribute('data-route-color'),
          d: w.getAttribute('d'),
        }));
        const bgEls = Array.from(el.querySelectorAll('[data-stage-wire="background"]'));
        const minBgOpacity = bgEls.reduce(
          (min, w) => Math.min(min, Number(w.getAttribute('data-effective-opacity') ?? w.getAttribute('opacity') ?? '1')),
          1,
        );
        const coloredBgCount = bgEls.filter((w) => (w.getAttribute('stroke') ?? '').startsWith('#')).length;
        return {
          intermediateCards,
          bridgeCount,
          throughCardWires,
          running,
          backgroundCount: bgEls.length,
          minBgOpacity,
          coloredBgCount,
        };
      });

    const runningAudit = await auditOpaqueAndEdgeOnly();
    expect(runningAudit.bridgeCount).toBe(0);
    expect(runningAudit.throughCardWires).toEqual([]);
    for (const card of runningAudit.intermediateCards) {
      expect(card.alpha).toBe(1);
      expect(card.inlineBg).toBe('');
      expect(card.hasTraversedAttr).toBe(false);
    }
    expect(runningAudit.backgroundCount).toBeGreaterThan(0);
    expect(runningAudit.minBgOpacity).toBeGreaterThanOrEqual(0.45);
    expect(runningAudit.coloredBgCount).toBe(runningAudit.backgroundCount);
    expect(runningAudit.running).toHaveLength(4);
    const sharedRightWires = runningAudit.running.filter((w) =>
      (w.edgeId ?? '').startsWith('rule:流媒体->node:香港 01'),
    );
    expect(sharedRightWires).toHaveLength(2);
    expect(sharedRightWires[0].color).not.toBe(sharedRightWires[1].color);
    expect(sharedRightWires[0].d).not.toBe(sharedRightWires[1].d);
    for (const rw of sharedRightWires) {
      const sameRoute = runningAudit.running.filter((w) => w.routeKey === rw.routeKey);
      expect(sameRoute).toHaveLength(2);
      expect(sameRoute[0].color).toBe(sameRoute[1].color);
    }

    // Focusing a rule card also keeps rule cards 100% opaque with zero through-card bridges
    await stage.locator('[data-stage-card="rule"][data-stage-card-id="rule:开发"]').click();
    await expect(stage.locator('[data-stage-card="rule"][data-stage-card-id="rule:开发"]')).toHaveAttribute('data-active', 'true');
    const focusedAudit = await auditOpaqueAndEdgeOnly();
    expect(focusedAudit.bridgeCount).toBe(0);
    expect(focusedAudit.throughCardWires).toEqual([]);
    for (const card of focusedAudit.intermediateCards) {
      expect(card.alpha).toBe(1);
      expect(card.inlineBg).toBe('');
    }
    await stage.locator('[data-stage-card="rule"][data-stage-card-id="rule:开发"]').click();

    // Chained route (App -> Rule -> Relay -> Node) also keeps both rule & relay cards 100% opaque with zero through-card wires
    const liveChained = {
      flowId: 'chained-live-opaque-1',
      targetHost: 'chat.openai.com',
      targetPort: 443,
      network: 'tcp',
      matchedRule: 'AI 服务',
      outboundTag: '新加坡 静态出口',
      policyTag: 'AI 服务',
      processName: 'Discord',
      relayChain: ['香港 01', '新加坡 静态出口'],
      bytesDown: 0,
      bytesUp: 1024,
      throughputDownBps: 0,
      throughputUpBps: 80_000,
      startedAtUnixMs: Date.now() + 20,
      durationMs: 100,
    };
    await pushConnections([...initial10, liveSharedA, liveSharedB, liveChained]);
    await expect(stage.locator('[data-stage-card="relay"]')).toHaveCount(1);
    const chainedAudit = await auditOpaqueAndEdgeOnly();
    expect(chainedAudit.bridgeCount).toBe(0);
    expect(chainedAudit.throughCardWires).toEqual([]);
    const relayCards = chainedAudit.intermediateCards.filter((c) => c.col === 'relay');
    expect(relayCards).toHaveLength(1);
    for (const card of chainedAudit.intermediateCards) {
      expect(card.alpha).toBe(1);
      expect(card.inlineBg).toBe('');
      expect(card.hasTraversedAttr).toBe(false);
    }
  });
});
