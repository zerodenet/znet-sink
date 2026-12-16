import { mobileAppConfig } from './mobile-app-config';
import { test, expect, type Page } from '@playwright/test';

interface FixtureOptions {
  proxyModeStatus: {
    currentMode: 'rule' | 'global' | 'direct' | null;
    requiresReconnect: boolean;
    reason?: string;
    message?: string;
  };
  holdConnect?: boolean;
  holdDisconnect?: boolean;
  connectError?: {
    code?: string;
    message: string;
    details?: Record<string, unknown>;
  };
}

interface HomeFixtureController {
  calls: { command: string; args?: Record<string, unknown> }[];
  resolveConnect: () => void;
  rejectConnect: (message: string) => void;
  resolveDisconnect: () => void;
  rejectDisconnect: (message: string) => void;
}

async function openMobileV2Home(page: Page, options: FixtureOptions) {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript((opts: FixtureOptions & { app: typeof mobileAppConfig }) => {
    opts.app.systemProxy.tun.enabled = true;
    const calls: { command: string; args?: Record<string, unknown> }[] = [];
    let connectResolvers: { resolve: () => void; reject: (err: unknown) => void }[] = [];
    let disconnectResolvers: { resolve: () => void; reject: (err: unknown) => void }[] = [];

    const disconnectedStatus = {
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

    const platformSnapshot = {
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

    const controller: HomeFixtureController = {
      calls,
      resolveConnect() {
        const next = connectResolvers.shift();
        next?.resolve();
      },
      rejectConnect(message: string) {
        const next = connectResolvers.shift();
        next?.reject({ code: 'internal', message });
      },
      resolveDisconnect() {
        const next = disconnectResolvers.shift();
        next?.resolve();
      },
      rejectDisconnect(message: string) {
        const next = disconnectResolvers.shift();
        next?.reject({ code: 'internal', message });
      },
    };

    (window as unknown as { __homeFixture: HomeFixtureController }).__homeFixture = controller;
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
            return structuredClone(platformSnapshot);
          case 'get_mobile_system_integration_status':
            return {
              ignoringBatteryOptimizations: true,
              autoStartEnabled: false,
              manufacturer: 'Fixture',
              oemBatteryAvailable: false,
              autoStartSettingsAvailable: false,
            };
          case 'gui_proxy_mode_status':
            return structuredClone(opts.proxyModeStatus);
          case 'gui_connection_status':
            return structuredClone(disconnectedStatus);
          case 'gui_self_test_snapshot':
            return {
              activeProxyConfigId: 'prof-1',
              coreAvailable: true,
              blockingIssues: [],
            };
          case 'gui_core_overview':
            return {
              available: true,
              process: { state: 'not_started', kernel: 'zero' },
              health: { healthy: false, engine_version: '0.0.3-fixture', outbound_devices: [] },
              stats: { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 },
              policy_groups: [
                {
                  name: '自动选择',
                  kind: 'selector',
                  selected: 'HK-01',
                  members: [{ tag: 'HK-01', protocol: 'vless', alive: true, delay_ms: 42 }],
                },
              ],
              capabilities: { available: true, global_limitations: [] },
            };
          case 'gui_policy_groups':
            return [
              {
                name: '自动选择',
                kind: 'selector',
                selected: 'HK-01',
                members: [{ tag: 'HK-01', protocol: 'vless', alive: true, delay_ms: 42 }],
              },
            ];
          case 'gui_tun_status':
            return {
              key: 'tun',
              supported: true,
              enabled: false,
              state: 'stopped',
              mtu: 1500,
              dualStack: true,
              dnsHijack: true,
            };
          case 'proxy_config_get':
            return { id: 'prof-1', revision: 1, name: '测试配置', content: { outbounds: [] } };
          case 'proxy_config_list':
            return [
              {
                id: 'prof-1',
                revision: 1,
                name: '测试配置',
                active: true,
                kernel: 'zero',
                format: 'json',
                updatedAtUnixMs: 1700000000000,
                createdAtUnixMs: 1700000000000,
                content: {
                  outbounds: [{ tag: 'HK-01', protocol: { type: 'vless' } }],
                  route: { rules: [], final: { type: 'outbound', outbound: 'HK-01' } },
                },
                capabilities: {},
              },
            ];
          case 'subscription_list':
            return [];
          case 'app_config_get':
            return structuredClone(opts.app);
          case 'gui_user_rule_sets_list':
            return { revision: '1', ruleSets: [] };
          case 'builtin_rule_set_list':
            return [];
          case 'gui_connect':
            if (opts.connectError) {
              throw structuredClone(opts.connectError);
            }
            if (opts.holdConnect) {
              return new Promise((resolve, reject) => {
                connectResolvers.push({
                  resolve: () => resolve(structuredClone(disconnectedStatus)),
                  reject,
                });
              });
            }
            return structuredClone(disconnectedStatus);
          case 'gui_disconnect':
            if (opts.holdDisconnect) {
              return new Promise((resolve, reject) => {
                disconnectResolvers.push({
                  resolve: () => resolve(structuredClone(disconnectedStatus)),
                  reject,
                });
              });
            }
            return structuredClone(disconnectedStatus);
          case 'gui_traffic_stats':
            return { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 };
          case 'gui_connections':
            return { items: [], total: 0 };
          case 'logs_list':
          case 'logs_query':
            return { items: [], hasMore: false };
          case 'gui_config_proxy_nodes':
          case 'gui_config_policy_groups':
            return [];
          case 'gui_zero_capabilities':
            return { available: true, global_limitations: [] };
          case 'set_mobile_system_bar_style':
            return { applied: true };
          default:
            return null;
        }
      },
    };
  }, { ...options, app: mobileAppConfig });

  await page.goto('/mobile-v2-home.html');
  await expect(page.locator('[data-fixture-ready="true"]')).toBeVisible();
}

test('Scenario A: mode: null renders 未确认 and leaves all three proxy mode segments unselected', async ({
  page,
}) => {
  await openMobileV2Home(page, {
    proxyModeStatus: {
      currentMode: null,
      requiresReconnect: true,
      reason: '运行态代理模式切换结果未确认',
    },
  });

  // HomeView must explicitly display "未确认" status notice
  await expect(page.getByRole('status').filter({ hasText: '未确认' })).toBeVisible();

  // All three mode buttons ("规则", "全局", "直连") must be unselected
  const modeGroup = page.getByLabel('代理模式');
  await expect(modeGroup).toBeVisible();
  for (const label of ['规则', '全局', '直连']) {
    const item = modeGroup.locator('[data-slot="segmented-item"]', { hasText: label });
    await expect(item).toBeVisible();
    const ariaPressed = await item.getAttribute('aria-pressed');
    const ariaChecked = await item.getAttribute('aria-checked');
    const dataState = await item.getAttribute('data-state');
    expect(ariaPressed, `${label} must not have aria-pressed="true"`).not.toBe('true');
    expect(ariaChecked, `${label} must not have aria-checked="true"`).not.toBe('true');
    expect(dataState, `${label} must not have data-state="on"`).not.toBe('on');
    await expect(item).toHaveAttribute('data-state', 'off');
  }
});

test('Scenario B: tapping power while connecting preempts with gui_disconnect, ignores 3rd tap, and drops late connect rejection', async ({
  page,
}) => {
  await openMobileV2Home(page, {
    proxyModeStatus: {
      currentMode: 'rule',
      requiresReconnect: false,
    },
    holdConnect: true,
    holdDisconnect: true,
  });

  const countCalls = (cmd: string) =>
    page.evaluate(
      (name) =>
        (window as unknown as { __homeFixture: HomeFixtureController }).__homeFixture.calls.filter(
          (c) => c.command === name,
        ).length,
      cmd,
    );

  // 1st click: start connecting (gui_connect stays pending)
  const powerBtn = page.getByRole('button', { name: '开启代理连接' });
  await expect(powerBtn).toBeVisible();
  await powerBtn.click();

  await expect.poll(() => countCalls('gui_connect')).toBe(1);
  const connectingBtn = page.getByRole('button', { name: '正在连接' });
  await expect(connectingBtn).toBeVisible();
  await expect(connectingBtn).toHaveAttribute('aria-busy', 'true');

  // 2nd click while gui_connect is still pending: MUST preempt and invoke gui_disconnect!
  await connectingBtn.click();
  await expect.poll(() => countCalls('gui_disconnect')).toBe(1);

  // 3rd click while gui_disconnect is still pending: MUST NOT invoke duplicate gui_disconnect!
  await connectingBtn.click();
  await page.waitForTimeout(100);
  expect(await countCalls('gui_disconnect')).toBe(1);

  // Resolve gui_disconnect first, then let preempted gui_connect reject late.
  await page.evaluate(() => {
    (window as unknown as { __homeFixture: HomeFixtureController }).__homeFixture.resolveDisconnect();
  });
  await expect(page.getByRole('button', { name: '开启代理连接' })).toBeVisible();

  await page.evaluate(() => {
    (window as unknown as { __homeFixture: HomeFixtureController }).__homeFixture.rejectConnect(
      'vpn-prepare-cancelled',
    );
  });
  await page.waitForTimeout(150);

  // Must NOT open error sheet and must stay cleanly disconnected with no lastActionError
  await expect(page.getByText('连接失败')).toHaveCount(0);
  await expect(page.getByText('断开失败')).toHaveCount(0);
  await expect(page.locator('[data-connection-state="disconnected"]')).toBeVisible();
  await expect(page.locator('[data-last-action-error=""]')).toBeVisible();
  await expect(page.getByRole('status').filter({ hasText: '未连接' })).toBeVisible();
});

test('connect failure detail shows only fixed classification and never raw host text', async ({
  page,
}) => {
  const sentinel = 'PRIVATE_SENTINEL_NODE_AND_TOKEN';
  await openMobileV2Home(page, {
    proxyModeStatus: {
      currentMode: 'rule',
      requiresReconnect: false,
    },
    connectError: {
      code: 'invalid_argument',
      message: sentinel,
      details: {
        reason: 'kernel_config_validation',
        connectStage: 'prepare',
        connectReason: 'kernel_config_validation',
        connectTimings: {
          admissionMs: 1,
          prepareMs: 12,
          startCallMs: 30002,
          totalMs: 30015,
          raw: sentinel,
        },
        raw: sentinel,
      },
    },
  });

  await page.getByRole('button', { name: '开启代理连接' }).click();
  await expect(page.getByText('连接失败')).toBeVisible();
  await expect(page.getByText('未能建立连接，请检查配置与网络权限后重试。')).toBeVisible();
  await expect(page.getByText(sentinel)).toHaveCount(0);

  await page.getByRole('button', { name: '详情' }).click();
  await expect(
    page.getByText(
      '失败阶段：配置准备与校验；原因：配置未通过内核校验。耗时：准入 1ms；准备 12ms；调用 30002ms；总计 30015ms。',
    ),
  ).toBeVisible();
  await expect(page.getByText(sentinel)).toHaveCount(0);
});

test('connect failure distinguishes kernel readiness timeout and service wait timeout with safe timings', async ({
  page,
}) => {
  await openMobileV2Home(page, {
    proxyModeStatus: {
      currentMode: 'rule',
      requiresReconnect: false,
    },
    connectError: {
      code: 'internal',
      message: 'PRIVATE_SENTINEL_TIMEOUT',
      details: {
        reason: 'core-start-failed',
        connectStage: 'runtime',
        connectReason: 'start_timeout_in_progress',
        connectTimings: {
          admissionMs: 2,
          prepareMs: 35,
          startCallMs: 30001,
          totalMs: 30038,
        },
      },
    },
  });

  await page.getByRole('button', { name: '开启代理连接' }).click();
  await expect(page.getByText('连接失败')).toBeVisible();
  await page.getByRole('button', { name: '详情' }).click();
  await expect(
    page.getByText(
      '失败阶段：内置内核启动；原因：内核就绪超时。耗时：准入 2ms；准备 35ms；调用 30001ms；总计 30038ms。',
    ),
  ).toBeVisible();
  await expect(page.getByText('PRIVATE_SENTINEL_TIMEOUT')).toHaveCount(0);
});

test('connect failure service wait timeout uses fixed service stage label', async ({ page }) => {
  await openMobileV2Home(page, {
    proxyModeStatus: {
      currentMode: 'rule',
      requiresReconnect: false,
    },
    connectError: {
      code: 'internal',
      message: 'PRIVATE_SENTINEL_SERVICE_TIMEOUT',
      details: {
        reason: 'vpn-start-timeout',
        connectStage: 'service',
        connectReason: 'vpn-start-timeout',
        connectTimings: {
          startCallMs: 35002,
          totalMs: 35040,
        },
      },
    },
  });

  await page.getByRole('button', { name: '开启代理连接' }).click();
  await expect(page.getByText('连接失败')).toBeVisible();
  await page.getByRole('button', { name: '详情' }).click();
  await expect(
    page.getByText(
      '失败阶段：移动 VPN 服务启动；原因：服务等待超时。耗时：调用 35002ms；总计 35040ms。',
    ),
  ).toBeVisible();
  await expect(page.getByText('PRIVATE_SENTINEL_SERVICE_TIMEOUT')).toHaveCount(0);
});

test('connect failure without fixed classification falls back to generic text without raw error', async ({
  page,
}) => {
  const sentinel = 'PRIVATE_SENTINEL_UNCLASSIFIED';
  await openMobileV2Home(page, {
    proxyModeStatus: {
      currentMode: 'rule',
      requiresReconnect: false,
    },
    connectError: {
      code: 'internal',
      message: sentinel,
      details: {
        connectStage: 'unexpected-stage',
        connectReason: 'unexpected-reason',
        connectTimings: { totalMs: 5, raw: sentinel },
      },
    },
  });

  await page.getByRole('button', { name: '开启代理连接' }).click();
  await expect(page.getByText('连接失败')).toBeVisible();
  await expect(page.getByText(sentinel)).toHaveCount(0);

  await page.getByRole('button', { name: '详情' }).click();
  await expect(
    page.getByText('未能建立连接，请检查配置与网络权限后重试。').last(),
  ).toBeVisible();
  await expect(page.getByText(/耗时：/)).toHaveCount(0);
  await expect(page.getByText(sentinel)).toHaveCount(0);
});
