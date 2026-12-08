import { test, expect, type Page } from '@playwright/test';

interface PolishFixtureCall {
  command: string;
  args?: Record<string, unknown>;
}

async function openUiPolishFixture(
  page: Page,
  view: 'add-sheet' | 'nodes' | 'connections' | 'settings' | 'tun' | 'advanced',
  options?: {
    dualStackOverride?: boolean;
    sniff?: boolean;
    sniffOverrideDestination?: boolean;
  },
) {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript((opts: {
    dualStackOverride?: boolean;
    sniff?: boolean;
    sniffOverrideDestination?: boolean;
  }) => {
    const calls: PolishFixtureCall[] = [];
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
              kernelState: 'idle',
              vpnState: 'off',
              observationState: 'idle',
              coreInstanceId: null,
              profileId: null,
              configRevision: null,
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
              connected: false,
              stage: 'disconnected',
              core_available: true,
              process: { state: 'not_started', kernel: 'zero' },
              system_proxy: null,
              system_proxy_owned: false,
              health: { healthy: false, engine_version: '0.0.3-fixture', outbound_devices: [] },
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
              process: { state: 'not_started', kernel: 'zero' },
              health: { healthy: false, engine_version: '0.0.3-fixture', outbound_devices: [] },
              stats: { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 },
              policy_groups: [],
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
          case 'subscriptions_list':
          case 'plugins_list':
          case 'gui_list_rules':
          case 'gui_list_policy_groups':
            return [];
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
          case 'gui_get_active_profile_settings':
            return {
              profileId: 'prof-1',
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

    // 2. ConnectionsView
    await openUiPolishFixture(page, 'connections');
    const connHeader = page.locator('header').first();
    const connTitle = page.getByRole('heading', { name: '连接', exact: true });
    const connCloseBtn = page.getByRole('button', { name: '批量关闭' });
    const chBox = await connHeader.boundingBox();
    const ctBox = await connTitle.boundingBox();
    const ccBox = await connCloseBtn.boundingBox();
    expect(chBox && ctBox && ccBox).toBeTruthy();
    expect(chBox!.height).toBeLessThanOrEqual(52);
    expect(Math.abs(ctBox!.x + ctBox!.width / 2 - 195)).toBeLessThanOrEqual(2);
    expect(ctBox!.x + ctBox!.width).toBeLessThan(ccBox!.x - 8);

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
});
