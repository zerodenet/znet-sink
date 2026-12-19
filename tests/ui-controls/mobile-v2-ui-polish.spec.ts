import { mobileAppConfig } from './mobile-app-config';
import { installBootstrapFixture } from '../mobile-launch/bootstrap-fixture';
import { test, expect, type Locator, type Page } from '@playwright/test';
import { mobileDetail } from './subscription-mobile';
import {
  LONG_RELEASE_NOTES,
  SHORT_RELEASE_NOTES,
  UNSAFE_RELEASE_NOTES,
} from './release-notes-fixtures';

// Release one mock poll after the UI has exposed the preceding progress state.
// A busy browser can otherwise finish the job between two assertions.
async function controlProbePolls(page: Page) {
  const releases: Array<() => void> = [];
  await page.exposeFunction('__waitForProbePoll', () =>
    new Promise<void>(resolve => releases.push(resolve)));
  return async () => {
    await expect.poll(() => releases.length).toBe(1);
    releases.shift()!();
  };
}

async function advanceLeg(page: Page, actor: Locator, segments: number) {
  const duration = Number(await actor.getAttribute('data-segment-duration-ms'));
  expect(duration).toBeGreaterThanOrEqual(420);
  expect(duration).toBeLessThanOrEqual(2200);
  await page.clock.fastForward(Math.ceil(duration * segments));
}

interface PolishFixtureCall {
  command: string;
  args?: Record<string, unknown>;
}

type BootError = 'invalid-snapshot' | 'raw-js' | 'other';

async function observeBoot(page: Page) {
  await page.addInitScript(() => {
    const errors = new Set<BootError>();
    const state = window as unknown as {
      __uiPolishCalls: PolishFixtureCall[];
      __ZNET_LAUNCH_TRACE__?: { webMarks: { stage: string }[] };
      readBootHistory: () => object;
    };
    state.readBootHistory = () => ({
      calls: state.__uiPolishCalls.filter(call => call.command === 'mobile_bootstrap_snapshot').length,
      committed: !!state.__ZNET_LAUNCH_TRACE__?.webMarks.some(mark => mark.stage === 'bootstrap_committed'),
      errors: [...errors],
    });
    new MutationObserver(() => {
      for (const toast of document.querySelectorAll('[data-slot="mobile-status-toast"][data-toast-tone="error"]')) {
        const message = toast.querySelector('[data-kubai-toast-text]')?.textContent?.trim();
        if (message) errors.add(message === '读取启动状态失败' ? 'invalid-snapshot'
          : /Cannot read properties|proxyMode/.test(message) ? 'raw-js' : 'other');
      }
    }).observe(document, { childList: true, subtree: true, characterData: true, attributeFilter: ['data-toast-tone'] });
  });
}

function bootHistory(page: Page) {
  return page.evaluate(() => (window as unknown as { readBootHistory: () => object }).readBootHistory());
}

interface FixtureClientRelease {
  version: string;
  publishedAt?: string | null;
  notes: string | null;
  notesTruncated?: boolean;
}

async function openUiPolishFixture(
  page: Page,
  view:
    | 'add-sheet'
    | 'import-link'
    | 'nodes'
    | 'connections'
    | 'settings'
    | 'tun'
    | 'advanced'
    | 'connection-animation-settings'
    | 'client-update'
    | 'bottom-nav'
    | 'app-bypass'
    | 'shell-toast',
  options?: {
    dualStackOverride?: boolean;
    sniff?: boolean;
    sniffOverrideDestination?: boolean;
    connected?: boolean;
    initialConnections?: Array<Record<string, unknown>>;
    dogStyle?: 'yellow' | 'black' | 'brown' | 'crab';
    appVersion?: string;
    coreVersion?: string;
    ios?: boolean;
    kernelReleaseVersion?: string;
    kernelAsset?: string;
    kernelRejected?: boolean;
    rejectSharing?: boolean;
    lanAddress?: string;
    kernelReleaseVersions?: string[];
    holdInitialKernelCatalog?: boolean;
    tunEnabled?: boolean;
    appBypassMode?: 'all' | 'blacklist' | 'whitelist';
    appBypassPackages?: string[];
    exitSample?: { ip: string };
    systemProxyEnabled?: boolean;
    mode?: 'rule' | 'direct' | 'global';
    gridFixture?: 'group' | 'flat' | 'groups';
    subscriptionAvatars?: boolean;
    probeFixture?: boolean | 'mixed-members';
    profileOrderFixture?: boolean | 'imports' | 'inactive';
    forceGuide?: boolean;
    nullBootstrap?: boolean;
    dnsSettingsFixture?: boolean;
    clientReleases?: FixtureClientRelease[];
  },
) {
  await page.setViewportSize({ width: 390, height: 844 });
  await installBootstrapFixture(page);
  await page.addInitScript((opts: {
    app: typeof mobileAppConfig;
    nullBootstrap?: boolean;
    dualStackOverride?: boolean;
    sniff?: boolean;
    sniffOverrideDestination?: boolean;
    connected?: boolean;
    initialConnections?: Array<Record<string, unknown>>;
    dogStyle?: 'yellow' | 'black' | 'brown' | 'crab';
    appVersion?: string;
    coreVersion?: string;
    ios?: boolean;
    kernelReleaseVersion?: string;
    kernelAsset?: string;
    kernelRejected?: boolean;
    rejectSharing?: boolean;
    lanAddress?: string;
    kernelReleaseVersions?: string[];
    holdInitialKernelCatalog?: boolean;
    tunEnabled?: boolean;
    appBypassMode?: 'all' | 'blacklist' | 'whitelist';
    appBypassPackages?: string[];
    exitSample?: { ip: string };
    systemProxyEnabled?: boolean;
    mode?: 'rule' | 'direct' | 'global';
    gridFixture?: 'group' | 'flat' | 'groups';
    subscriptionAvatars?: boolean;
    probeFixture?: boolean | 'mixed-members';
    profileOrderFixture?: boolean | 'imports' | 'inactive';
    dnsSettingsFixture?: boolean;
    clientReleases?: FixtureClientRelease[];
  }) => {
    if (opts.dogStyle) {
      try {
        window.localStorage.setItem('zero.mobile.connectionDogStyle', opts.dogStyle);
      } catch {
        // Ignore storage errors in restricted contexts
      }
    }
    if (opts.probeFixture || opts.profileOrderFixture) {
      try {
        window.localStorage.setItem('zero_mobile_v2_onboarding_enabled', 'false');
      } catch {
        // Ignore storage errors in restricted contexts
      }
    }
    const calls: PolishFixtureCall[] = [];
    const initialDns = {
      enabled: true,
      dnsHijack: false,
      config: {
        servers: { cf: { type: 'doh', host: 'cloudflare-dns.com', path: '/dns-query', port: 443 } },
        default_server: 'cf',
        answer: { type: 'fake_ip', cidr: '198.19.0.0/16', ttl_seconds: 3600, exclude_domains: [] },
        dispatch: [{ condition: { type: 'domain', values: ['example.test'] }, server: 'cf' }],
      },
    };
    let dns = initialDns;
    let dnsVersion = 0;
    const gridNodes = [
      '香港 01', '香港 02', '台湾 01', '日本 东京 01', '日本 东京 高速流媒体专线 02',
      '新加坡 01', '新加坡 家庭宽带低延迟专线 02', '韩国 首尔 01', '美国 洛杉矶 01',
      '美国 洛杉矶 流媒体解锁 02', 'UnitedKingdomLondonPremiumLine-11', '德国 法兰克福 01',
    ].map((tag, index) => ({
      tag, type: ['vless', 'trojan', 'shadowsocks', 'hysteria2'][index % 4],
      delayMs: [26, 32, 46, 51, 64, 73, 86, 105, 167, 192, 1204, -1][index],
    }));
    const orderNodes = ['ALPHA-01', 'BETA-02', 'GAMMA-03', 'DELTA-04', 'EPSILON-05', 'ZETA-06'].map((tag, index) => ({
      tag, type: ['vless', 'trojan', 'shadowsocks', 'hysteria2'][index % 4],
    }));
    let orderActiveId: string | null = opts.profileOrderFixture === 'inactive' ? null : 'order-2';
    let orderGeneration = 0;
    const orderProfiles = [
      ['order-1', '测试订阅甲'],
      ['order-2', '测试订阅乙'],
      ['order-3', '测试订阅丙'],
      ['order-4', '测试订阅丁'],
    ].map(([id, name]) => ({
      id, name, format: 'zero', active: id === orderActiveId, revision: 1,
      createdAtUnixMs: 1700000000000, updatedAtUnixMs: 1700000000000,
      subscription: { url: `https://example.test/${id}`, enabled: true, nodeCount: orderNodes.length },
      content: { outbounds: orderNodes.map(({ tag, type }) => ({ tag, protocol: { type } })) },
    }));
    // Persist the simulated host across reloads, not the mobile store.
    const incremental = opts.profileOrderFixture === 'imports';
    const persistHost = () => {
      if (incremental) sessionStorage.setItem('fixture-host', JSON.stringify({ orderProfiles, orderActiveId, orderGeneration }));
    };
    if (incremental) {
      const saved = JSON.parse(sessionStorage.getItem('fixture-host') ?? 'null');
      orderProfiles.splice(0, orderProfiles.length, ...(saved?.orderProfiles ?? []));
      orderActiveId = saved?.orderActiveId ?? null;
      orderGeneration = saved?.orderGeneration ?? 0;
    } else if (opts.profileOrderFixture) {
      // A blocked receipt can still carry saved groups, but has no usable route.
      Object.assign(orderProfiles[0].subscription, { routingState: 'blocked', lastErrorReason: 'rule_provider_format' });
      Object.assign(orderProfiles[0].content, { outbound_groups: [
        { tag: 'p2', type: 'selector', outbounds: [orderNodes[2].tag, 'p1', orderNodes[0].tag] },
        { tag: 'p1', type: 'url_test', outbounds: [orderNodes[1].tag, orderNodes[3].tag, orderNodes[4].tag] },
        { tag: 'p3', type: 'selector', outbounds: [] },
      ] });
    }
    if (opts.profileOrderFixture) opts.app.activeProxyConfigId = orderActiveId;
    else if (!opts.probeFixture && !opts.gridFixture && !opts.subscriptionAvatars) opts.app.activeProxyConfigId = null;
    const probeScope = { profileId: opts.app.activeProxyConfigId, configRevision: '1', coreInstanceId: 1 };
    const connected = Boolean(opts.connected);
    let liveConnections: Array<Record<string, unknown>> = Array.isArray(opts.initialConnections)
      ? opts.initialConnections.map((item) => ({ ...item }))
      : [];
    const tunState = {
      enabled: opts.tunEnabled ?? false,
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
      appBypassMode: opts.appBypassMode ?? 'all',
      appBypassPackages: [...(opts.appBypassPackages ?? [])],
    };
    const fixtureInstalledApps = [
      {
        packageName: 'com.android.chrome',
        label: 'Chrome',
        isSystem: false,
        iconDataUrl: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
      },
      {
        packageName: 'org.mozilla.firefox',
        label: 'Firefox',
        isSystem: false,
        iconDataUrl: null,
      },
      {
        packageName: 'com.android.settings',
        label: '系统设置',
        isSystem: true,
        iconDataUrl: null,
      },
    ];
    Object.assign(opts.app.systemProxy.tun, tunState);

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
    let selectedKernel = 'bundled';
    let holdNextKernelCatalog = Boolean(opts.holdInitialKernelCatalog);
    let resolveHeldKernelCatalog: (() => void) | null = null;
    let rejectHeldKernelCatalog: ((reason?: unknown) => void) | null = null;
    let savedPreferences = { clientAutoCheck: false, clientChannel: 'stable', kernelChannel: 'stable' };
    let savedPrefRevision = 1;
    let savedPrefOperation: Record<string, unknown> | null = null;
    let holdNextClientCatalog = false;
    let resolveHeldClientCatalog: (() => void) | null = null;
    const kernelVersions = opts.kernelReleaseVersions ?? [opts.kernelReleaseVersion ?? '0.0.1'];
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
    const scene = {
      async read(command: string, args?: Record<string, unknown>): Promise<unknown> {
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
              expectedRevision: savedPrefRevision.toString(16).padStart(64, '0'),
              schedulerState: 'native-foreground',
              operation: savedPrefOperation,
            };
          case 'mobile_release_preferences_save': {
            const nextPrefs = (args?.preferences as typeof savedPreferences) ?? savedPreferences;
            const operationId = String(args?.operationId ?? '00000000000000000000000000000001');
            const expectedRevision = String(args?.expectedRevision ?? savedPrefRevision.toString(16).padStart(64, '0'));
            const beforeEpoch = savedPrefRevision.toString(16).padStart(64, '0');
            savedPrefRevision += 1;
            const afterEpoch = savedPrefRevision.toString(16).padStart(64, '0');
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
              expectedRevision: savedPrefRevision.toString(16).padStart(64, '0'),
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
              expectedRevision: savedPrefRevision.toString(16).padStart(64, '0'),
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
              platform: opts.ios ? 'ios' : 'android',
              checkedAtUnixMs: '1788697000000',
              catalogLimit: 30,
              requestId: `req-${source}-${channel}`,
              responseStatus: 200,
              reusedValidatedCache: false,
              targetStatus: source === 'kernel' ? (opts.ios ? 'bundled-via-client' : 'android-kernel-plugin') : (opts.ios ? 'installation-not-adapted' : 'android-system-installer'),
              targetReason: '',
              releases:
                source === 'kernel'
                  ? kernelVersions.map((version) => {
                      const tagName = version.startsWith('v') ? version : `v${version}`;
                      return {
                        tagName,
                        version,
                        channel,
                        kernelChannel: channel === 'stable' ? 'stable' : channel === 'preview' ? 'beta' : 'nightly',
                        publishedAt: null,
                        notes: null,
                        notesTruncated: false,
                        releaseUrl: `https://github.com/zerodenet/core/releases/tag/${tagName}`,
                        androidAssets: opts.kernelAsset ? [{
                          assetId: '52', name: opts.kernelAsset, sha256: '1'.repeat(64), sizeBytes: '8000',
                          url: `https://github.com/zerodenet/core/releases/download/${tagName}/${opts.kernelAsset}`,
                        }] : undefined,
                      };
                    })
                  : (opts.clientReleases ?? []).map((release) => {
                      const tagName = release.version.startsWith('v') ? release.version : `v${release.version}`;
                      return {
                        tagName,
                        version: release.version.replace(/^v/, ''),
                        channel,
                        kernelChannel: null,
                        publishedAt: release.publishedAt ?? null,
                        notes: release.notes,
                        notesTruncated: release.notesTruncated ?? false,
                        releaseUrl: `https://github.com/zerodenet/znet-sink/releases/tag/${tagName}`,
                      };
                    }),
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
          case 'gui_network_probe':
            if (!args?.managedExit || !opts.exitSample) throw new Error('Exit unavailable');
            return opts.exitSample;
          case 'mobile_kernel_manager': {
            if (args?.action === 'lan-address') return { address: opts.lanAddress ?? '192.168.1.42' };
            if (args?.action === 'install') return { installer: 'opened' };
            if (args?.action === 'select') selectedKernel = String(args.value);
            return { source: selectedKernel, path: '/data/app/' + selectedKernel + '/lib/arm64/libznet_mobile_runtime.so',
              pid: selectedKernel === 'bundled' ? 101 : 102, version: '0.0.3-dev.202612121159',
              warning: opts.kernelRejected ? '插件签名或兼容性校验失败' : undefined,
              plugin: opts.kernelRejected ? undefined : { id: 'plugin:org.zerodenet.znetsink.kernel.debug', version: '0.0.3', build: 'plugin-123' } };
          }
          case 'kernel_detect_version':
            return { source: 'bundled', executablePath: '/data/app/base/lib/arm64/libznet_mobile_runtime.so',
              executableExists: true, version: '0.0.3-dev.202612121159' };
          case 'gui_mobile_platform_snapshot':
            return {
              platform: opts.ios ? 'ios' : 'android',
              mobile: true,
              minimumAndroidApi: 24,
              runtimeOwner: 'android-vpn-service',
              bundledKernelAvailable: true,
              coreDistribution: 'bundled-with-application',
              adaptationState: 'adapted',
              vpnSupported: true,
              reason: null,
              kernelState: connected || tunState.enabled ? 'ready' : 'idle',
              vpnState: connected || tunState.enabled ? 'taken-over' : 'off',
              observationState: connected ? 'active' : tunState.enabled ? 'live' : 'idle',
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
            return { currentMode: opts.mode ?? 'rule', requiresReconnect: false };
          case 'gui_connection_status':
            return {
              connected,
              state: connected ? 'connected' : 'disconnected',
              stage: connected ? 'connected' : 'disconnected',
              core_available: true,
              process: { state: connected ? 'running' : 'not_started', kernel: 'zero' },
              system_proxy: opts.systemProxyEnabled ? { enabled: true } : null,
              system_proxy_owned: opts.systemProxyEnabled ?? false,
              health: { healthy: connected, engine_version: coreVersion, outbound_devices: [] },
              stats: { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 },
              active_proxy_config_id: opts.app.activeProxyConfigId,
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
            if (opts.profileOrderFixture) {
              return structuredClone({
                ...opts.app,
                activeProxyConfigId: orderActiveId,
                selectionGeneration: orderGeneration,
              });
            }
            return structuredClone({ ...opts.app, selectionGeneration: 0 });
          case 'gui_user_rule_sets_list':
            return { revision: '1', ruleSets: [] };
          case 'builtin_rule_set_list':
            return [];
          case 'app_config_update': {
            const patch = args?.patch as { systemProxy: { tun?: Partial<typeof tunState>;
              localProxy?: Partial<typeof opts.app.systemProxy.localProxy>; bypassRules?: string[] } };
            if (patch.systemProxy.localProxy) {
              if (opts.rejectSharing) throw new Error('无法保存共享设置');
              Object.assign(opts.app.systemProxy.localProxy, patch.systemProxy.localProxy);
            }
            if (patch.systemProxy.bypassRules) opts.app.systemProxy.bypassRules = patch.systemProxy.bypassRules;
            Object.assign(tunState, patch.systemProxy.tun);
            Object.assign(opts.app.systemProxy.tun, patch.systemProxy.tun);
            return [structuredClone(opts.app), null];
          }
          case 'proxy_config_get':
            if (opts.profileOrderFixture) {
              const row = orderProfiles.find(profile => profile.id === args?.id);
              if (!row) throw { code: 'not_found' };
              return structuredClone({ ...row, active: row.id === orderActiveId });
            }
            return null;
          case 'proxy_config_list':
            if (opts.profileOrderFixture) {
              return structuredClone(orderProfiles.map(profile => ({
                ...profile, active: profile.id === orderActiveId,
              })));
            }
            if (opts.gridFixture) return [{
              id: 'prof-1', name: '星河网络', format: 'zero', active: true,
              updatedAtUnixMs: Date.now(), createdAtUnixMs: Date.now(),
              subscription: { url: 'https://example.test/feed', nodeCount: gridNodes.length },
              content: { outbounds: gridNodes.map(({ tag, type }) => ({ tag, protocol: { type } })) },
            }];
            if (opts.subscriptionAvatars) {
              const icon = 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" fill="#086dcc"/><path fill="white" d="M3 24L13 7L20 18L24 12L30 24Z"/></svg>');
              return [
                { name: '星河网络', fetchSiteIcon: true, siteIconDataUrl: null },
                { name: 'Orbit', fetchSiteIcon: true, siteIconDataUrl: 'data:image/png;base64,AAAA' },
                { name: '山海云', fetchSiteIcon: true, siteIconDataUrl: icon },
                { name: '北辰', fetchSiteIcon: false, siteIconDataUrl: icon },
              ].map(({ name, ...source }, index) => ({
                id: 'prof-' + (index + 1), name, format: 'zero', active: index === 0,
                updatedAtUnixMs: Date.now(), createdAtUnixMs: Date.now(),
                subscription: { ...source, url: 'https://example.test/feed/' + index, nodeCount: 3 },
                content: { outbounds: [] },
              }));
            }
            if (opts.probeFixture) {
              return [
                {
                  id: 'prof-1',
                  name: 'Test Sub',
                  format: 'zero',
                  active: true,
                  updatedAtUnixMs: Date.now(),
                  createdAtUnixMs: Date.now(),
                  content: {
                    outbounds: [
                      { tag: 'HK-01', protocol: { type: 'vless' } },
                      { tag: 'SG-01', protocol: { type: 'trojan' } },
                      { tag: 'US-01', protocol: { type: 'shadowsocks' } },
                    ],
                  },
                },
              ];
            }
            return [];
          case 'proxy_config_set_active': {
            if (!opts.profileOrderFixture) return null;
            const id = String(args?.id ?? '');
            const target = orderProfiles.find(profile => profile.id === id);
            if (!target) throw { code: 'not_found' };
            if (orderActiveId !== id) {
              orderActiveId = id;
              orderGeneration += 1;
            }
            opts.app.activeProxyConfigId = orderActiveId;
            persistHost();
            return { trigger: 'switch-config', profileId: id, status: 'not-submitted' };
          }
          case 'proxy_config_sync_subscription': {
            if (!opts.profileOrderFixture) return null;
            const id = String(args?.id ?? '');
            const target = orderProfiles.find(profile => profile.id === id);
            if (!target) throw { code: 'not_found' };
            target.revision += 1;
            target.updatedAtUnixMs = Date.now();
            persistHost();
            return {
              config: structuredClone({ ...target, active: target.id === orderActiveId }),
              contentUpdated: true,
              ruleSetsUpdated: 0,
              applyOutcome: id === orderActiveId ? { trigger: 'subscription-updated', profileId: id, status: 'not-submitted' } : null,
            };
          }
          case 'subscriptions_list':
          case 'subscription_list':
          case 'plugins_list':
          case 'gui_list_rules':
            return [];
          case 'gui_list_policy_groups':
          case 'gui_policy_groups':
          case 'gui_config_policy_groups':
            if (opts.profileOrderFixture) return [{
              name: '测试组', kind: 'selector', selected: orderNodes[0].tag,
              outbounds: orderNodes.map(({ tag, type }) => ({ tag, type })),
            }];
            if (opts.gridFixture === 'flat') return [];
            if (opts.gridFixture === 'groups') return [
              { name: '节点选择', kind: 'selector', selected: gridNodes[0].tag, outbounds: gridNodes },
              { name: '亚洲优选', kind: 'urltest', selected: gridNodes[1].tag, outbounds: gridNodes.slice(0, 8) },
              { name: '流媒体', kind: 'selector', selected: gridNodes[4].tag, outbounds: gridNodes.slice(4, 10) },
              { name: '欧美线路', kind: 'selector', selected: gridNodes[8].tag, outbounds: gridNodes.slice(8) },
            ];
            if (opts.gridFixture === 'group') return [{
              name: '节点选择', kind: 'selector', selected: gridNodes[0].tag, outbounds: gridNodes,
            }];
            if (opts.probeFixture) {
              return [
                {
                  name: '节点选择',
                  kind: 'selector',
                  selected: '亚太自动',
                  outbounds: [
                    { tag: '亚太自动', type: 'urltest' },
                    opts.probeFixture === 'mixed-members'
                      ? { tag: 'US-01', type: 'shadowsocks' }
                      : { tag: '美国优选', type: 'selector' },
                  ],
                },
                {
                  name: '亚太自动',
                  kind: 'urltest',
                  selected: 'HK-01',
                  outbounds: [
                    { tag: 'HK-01', type: 'vless' },
                    { tag: 'SG-01', type: 'trojan' },
                  ],
                },
                {
                  name: '美国优选',
                  kind: 'selector',
                  selected: 'US-01',
                  outbounds: [{ tag: 'US-01', type: 'shadowsocks' }],
                },
              ];
            }
            return [];
          case 'gui_proxy_nodes':
            if (opts.profileOrderFixture) return orderNodes.map(({ tag, type }) => ({ tag, protocol: type, network: 'tcp', tls: true }));
            if (opts.gridFixture) return gridNodes.map(({tag, type}) => ({tag, protocol: type, network: 'tcp', tls: true}));
            if (opts.probeFixture) {
              return [
                { tag: 'HK-01', protocol: 'vless', transport: 'TCP', security: 'TLS' },
                { tag: 'SG-01', protocol: 'trojan', transport: 'TCP', security: 'TLS' },
                { tag: 'US-01', protocol: 'shadowsocks', transport: 'TCP', security: 'none' },
              ];
            }
            return [];
          case 'platform_clipboard_read':
            return await new Promise((resolve) => {
              (window as any).__finishFixturePaste = resolve;
            });
          case 'proxy_config_add_subscription':
            if (incremental) {
              const { url, name } = args?.input as { url: string; name: string };
              const config = {
                id: name, name, position: orderProfiles.length, format: 'zero', revision: 1, active: false,
                createdAtUnixMs: Date.now(), updatedAtUnixMs: Date.now(),
                subscription: { url, enabled: true, nodeCount: orderNodes.length },
                content: { outbounds: orderNodes.map(({ tag, type }) => ({ tag, protocol: { type } })) },
              };
              orderProfiles.push(config);
              persistHost();
              return { config: structuredClone(config), contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
            }
            throw { code: 'permission_denied', message: '测试拒绝添加配置' };
          case 'proxy_config_remove': {
            const { id } = args?.input as { id: string };
            const index = orderProfiles.findIndex(profile => profile.id === id);
            if (!incremental || index < 0 || orderActiveId === id) throw { code: 'conflict' };
            orderProfiles.splice(index, 1);
            persistHost();
            return { removedId: id, wasActive: false, nextActiveId: orderActiveId, stoppedRuntime: false };
          }
          case 'gui_probe_history':
            if (opts.profileOrderFixture) {
              const active = orderProfiles.find(profile => profile.id === orderActiveId);
              return {
                scope: { profileId: orderActiveId, configRevision: String(active?.revision ?? 1), coreInstanceId: 1 },
                observations: [],
              };
            }
            return { scope: probeScope, observations: [] };
          case 'gui_probe_job_start': {
            const req = (args?.request ?? {}) as { targetTags?: string[] };
            const tags = Array.isArray(req.targetTags) ? req.targetTags : [];
            const nextId = (((window as any).__probeJobSeq ?? 0) as number) + 1;
            (window as any).__probeJobSeq = nextId;
            (window as any).__probeJobs = (window as any).__probeJobs ?? {};
            const startedAtUnixMs = Date.now();
            const job = { scope: probeScope, startedAtUnixMs, deadlineAtUnixMs: startedAtUnixMs + 60000 };
            (window as any).__probeJobs[nextId] = { tags, polls: 0, cancelled: false, job };
            return {
              ...job, updatedAtUnixMs: startedAtUnixMs, id: nextId,
              kind: 'outbound',
              state: 'running',
              targetTags: tags,
              completed: 0,
              succeeded: 0,
              failed: 0,
              results: [],
            };
          }
          case 'gui_probe_job_get': {
            const id = Number(args?.jobId ?? 0);
            const rec = ((window as any).__probeJobs ?? {})[id];
            if (!rec) return null;
            await (window as Window & { __waitForProbePoll?: () => Promise<void> }).__waitForProbePoll?.();
            rec.polls += 1;
            if (rec.cancelled) {
              return {
                ...rec.job, updatedAtUnixMs: Date.now(), id,
                kind: 'outbound',
                state: 'cancelled',
                targetTags: rec.tags,
                completed: 1,
                succeeded: 1,
                failed: 0,
                results: [
                  { targetTag: rec.tags[0], reachable: true, latencyMs: 42, source: 'manual_outbound', observedAtUnixMs: Date.now() },
                ],
              };
            }
            if (rec.polls === 1) {
              return {
                ...rec.job, updatedAtUnixMs: Date.now(), id,
                kind: 'outbound',
                state: 'running',
                targetTags: rec.tags,
                completed: 1,
                succeeded: 1,
                failed: 0,
                results: [
                  { targetTag: rec.tags[0], reachable: true, latencyMs: 42, source: 'manual_outbound', observedAtUnixMs: Date.now() },
                ],
              };
            }
            return {
              ...rec.job, updatedAtUnixMs: Date.now(), id,
              kind: 'outbound',
              state: 'completed',
              targetTags: rec.tags,
              completed: rec.tags.length,
              succeeded: rec.tags.length,
              failed: 0,
              results: rec.tags.map((tag: string, idx: number) => ({
                targetTag: tag, source: 'manual_outbound', observedAtUnixMs: Date.now(),
                reachable: true,
                latencyMs: 42 + idx * 23,
              })).slice(Number(args?.since ?? 0)),
            };
          }
          case 'gui_probe_job_cancel': {
            const id = Number(args?.jobId ?? 0);
            const rec = ((window as any).__probeJobs ?? {})[id];
            if (rec) rec.cancelled = true;
            return { id, state: 'cancelled' };
          }
          case 'logs_list':
          case 'logs_query':
            return { items: [], hasMore: false };
          case 'gui_traffic_snapshot':
            return { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 };
          case 'tun_get_status':
          case 'gui_tun_status':
            return {
              supported: true,
              enabled: tunState.enabled,
              running: tunState.enabled,
              healthy: tunState.enabled,
              state: tunState.enabled ? 'running' : 'stopped',
              available: true,
              interface_name: tunState.enabled ? 'tun0' : null,
              system_proxy_supported: false,
              system_proxy_enabled: false,
              dual_stack: tunState.dualStack,
              mtu: tunState.mtu,
              bypass_lan: tunState.bypassLan,
            };
          case 'mobile_list_installed_apps':
            return fixtureInstalledApps;
          case 'mobile_get_app_bypass_config':
            return {
              mode: tunState.appBypassMode,
              packages: [...tunState.appBypassPackages],
            };
          case 'mobile_save_app_bypass_config': {
            const nextMode = String(args?.mode ?? 'all') as 'all' | 'blacklist' | 'whitelist';
            const nextPackages = Array.isArray(args?.packages)
              ? (args.packages as unknown[]).filter((v): v is string => typeof v === 'string')
              : [];
            tunState.appBypassMode = nextMode;
            tunState.appBypassPackages = [...nextPackages];
            Object.assign(opts.app.systemProxy.tun, { appBypassMode: nextMode, appBypassPackages: nextPackages });
            const requiresSelection = nextMode === 'whitelist' && nextPackages.length === 0;
            const config = { mode: nextMode, packages: nextPackages };
            if (!requiresSelection && tunState.enabled && args?.applyIfRunning === true) {
              return { config, applied: true, tunRunning: true, status: 'applied', message: '已应用分应用规则' };
            }
            return {
              config,
              applied: false,
              tunRunning: tunState.enabled,
              status: requiresSelection
                ? 'requires_selection'
                : tunState.enabled
                  ? 'saved_pending_apply'
                  : 'saved_pending_tun',
              message: requiresSelection
                ? '「经过代理」模式请至少选择 1 个应用后生效'
                : tunState.enabled
                  ? '规则已保存，点击「立即应用」生效'
                  : '已保存，连接 VPN 后生效',
            };
          }
          case 'gui_probe_settings_get':
            return { url: 'https://www.gstatic.com/generate_204', timeoutMs: 5000 };
          case 'gui_dns_edit_snapshot':
            if (opts.dnsSettingsFixture) return { config: dns.config, disabled: !dns.enabled, dnsHijack: dns.dnsHijack, digest: `dns-${dnsVersion}` };
            return { config: opts.app.dns, disabled: true, dnsHijack: true, digest: 'fixture-dns-digest' };
          case 'gui_apply_dns_config': {
            const input = args?.input as { expectedDigest: string; config: typeof dns.config; disabled: boolean; dnsHijack: boolean };
            if (input.expectedDigest !== `dns-${dnsVersion}`) throw new Error('DNS_CONFLICT: fixture');
            dns = { config: input.config, enabled: !input.disabled, dnsHijack: input.dnsHijack };
            dnsVersion++;
            return null;
          }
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
    (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {
      transformCallback: () => ++callbackId,
      invoke: async (command: string, args?: Record<string, unknown>) => {
        calls.push({ command, args });
        if (command === 'mobile_bootstrap_snapshot') {
          return opts.nullBootstrap ? null : window.fixtureBootstrap(scene.read);
        }
        return scene.read(command, args);
      },
    };
  }, { ...options, app: mobileAppConfig });

  await page.goto(`/mobile-v2-ui-polish.html?view=${view}${options?.forceGuide ? '&onboarding=1' : ''}`);
  await expect(page.locator('[data-fixture-ready="true"]')).toBeVisible();
}

test('Home shows the managed exit in a frameless row and jumps to the selected nested node', async ({ page }) => {
  await openUiPolishFixture(page, 'shell-toast', { connected: true, probeFixture: true,
    tunEnabled: true, exitSample: { ip: '203.0.113.42' },
  });
  const exit = page.locator('[data-home-exit]');
  const power = page.locator('[data-tour-target="power"] button');
  await expect(exit).toContainText('203.0.113.42');
  await expect(exit).toHaveText('203.0.113.42');
  await expect(page.locator('[data-home-capture]')).toHaveText('规则模式 · VPN 已连接');
  await expect(power).toHaveAccessibleName('断开代理连接');
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    const orb = (await power.boundingBox())!;
    const data = (await exit.boundingBox())!;
    expect(orb.x).toBeGreaterThan(data.x + data.width);
    expect(orb.x + orb.width).toBeLessThanOrEqual(width - 32);
    expect(await exit.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  }
  await exit.getByRole('button', { name: '隐藏出口 IP' }).click();
  await expect(exit).not.toContainText('203.0.113.42');
  const card = page.locator('[data-tour-target="profile"]');
  await expect(card.getByRole('button')).toHaveCount(1);
  await card.getByRole('button').click();
  await expect(page.getByRole('button', { name: '收起分组 亚太自动' })).toBeVisible();
  await expect(page.locator('[data-node-target]')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('[data-node-target]')).toBeInViewport();
  const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
  expect(calls.filter(c => c.command === 'gui_network_probe').map(c => c.args)).toEqual([{ managedExit: true }]);
  expect(calls.some(c => ['gui_select_policy', 'gui_connect', 'gui_disconnect'].includes(c.command))).toBe(false);
});

for (const [mode, tunEnabled, systemProxyEnabled, expected] of [
  ['global', false, true, '全局模式 · VPN 未确认'],
  ['rule', true, true, '规则模式 · VPN 已连接'],
  ['direct', false, false, '直连模式 · VPN 未确认'],
] as const) {
  test('Home capture label: ' + expected, async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { connected: true, probeFixture: true,
      tunEnabled, systemProxyEnabled, mode, exitSample: { ip: '203.0.113.42' } });
    await expect(page.getByRole('switch')).toHaveCount(0);
    await expect(page.locator('[data-tour-target="power"]')).toHaveCount(1);
    const label = page.locator('[data-home-capture]');
    await expect(label).toHaveText(expected);
    await expect(label.locator('.text-m-amber-text')).toHaveCount(!tunEnabled ? 1 : 0);
    await page.setViewportSize({ width: 320, height: 720 });
    await expect(page.locator('[data-home-exit]')).toBeVisible();
    expect(await label.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.getByRole('button', { name: '隐藏出口 IP' }).click();
    await expect(label).toHaveText(expected);
  });
}

test('Home wraps long IPv6 addresses without squeezing the eye or power control', async ({ page }) => {
  const ip = '2001:0db8:1234:5678:abcd:abcd:1234:5678';
  await openUiPolishFixture(page, 'shell-toast', { connected: true, probeFixture: true,
    gridFixture: 'group', exitSample: { ip } });
  const address = page.locator('[data-exit-address]');
  await expect(address).toHaveText(ip);
  // Measure the resting control, not the transient 1.045x connection pulse.
  await expect(page.locator('[data-power-phase="connected"][data-power-pulse="idle"]')).toBeVisible();
  for (const width of [320, 360, 390, 430]) {
    await page.setViewportSize({ width, height: 844 });
    const text = (await address.boundingBox())!;
    const eye = (await page.locator('[data-home-exit] svg').boundingBox())!;
    const orb = (await page.locator('[data-tour-target="power"] button').boundingBox())!;
    expect(text.height).toBeGreaterThanOrEqual(40);
    expect(text.height).toBeLessThanOrEqual(60);
    expect(await address.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    expect(text.x + text.width).toBeLessThan(eye.x);
    expect(eye.width).toBe(17);
    expect(eye.x + eye.width).toBeLessThan(orb.x);
    expect(orb.width).toBeCloseTo(width < 360 ? 84 : 100, 0);
    expect(orb.height).toBeCloseTo(orb.width, 0);
  }
  await page.getByRole('button', { name: '隐藏出口 IP' }).click();
  await expect(address).toHaveText('••••••••');
  await page.getByRole('button', { name: '显示出口 IP' }).click();
  await expect(address).toHaveText(ip);
});

test('Home opens a flat inventory without inventing a selected node or probing offline', async ({ page }) => {
  await openUiPolishFixture(page, 'shell-toast', { probeFixture: true, gridFixture: 'flat' });
  await expect(page.locator('[data-home-capture]')).toHaveCount(0);
  await expect(page.locator('[data-slot="mobile-status-toast"]')).toHaveCount(0);
  await expect(page.locator('[data-home-exit]')).toHaveCount(0);
  await expect(page.locator('[data-home-node-summary]')).toContainText('暂无节点');
  await page.locator('[data-home-profile-jump]').click();
  const inventory = page.getByRole('region', { name: '当前配置 星河网络' });
  await expect(inventory.getByRole('button', { name: /^德国 法兰克福 01/ })).toBeInViewport();
  await expect(inventory.getByRole('button', { name: /^香港 01/ })).toBeVisible();
  await expect(page.locator('[data-node-target]')).toHaveCount(0);
  const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
  expect(calls.some(c => c.command === 'gui_network_probe')).toBe(false);
});

test('Home respects the disabled lookup preference even when connected', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('zero.mobile.homeExit.enabled', 'false'));
  await openUiPolishFixture(page, 'shell-toast', { connected: true, probeFixture: true });
  await expect(page.getByText('出口 IP 检测已关闭')).toBeVisible();
  await expect(page.locator('[data-slot="mobile-status-toast"]')).toHaveCount(0);
  const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
  expect(calls.some(c => c.command === 'gui_network_probe')).toBe(false);
});

test('Home probe failure does not imply a failed connection', async ({ page }) => {
  await openUiPolishFixture(page, 'shell-toast', { connected: true, probeFixture: true });
  await expect(page.getByText('出口信息暂不可用')).toBeVisible();
  await expect(page.getByRole('button', { name: '断开代理连接' })).toBeEnabled();
  await expect(page.locator('[data-home-exit]')).toHaveCount(0);
});

test('Android DNS advanced options preserve hidden ranges and capture choice; read back the saved exception', async ({ page }) => {
  await openUiPolishFixture(page, 'settings', { dnsSettingsFixture: true });
  await page.getByRole('button', { name: /高级设置/ }).click();
  const openDns = () => page.getByRole('button', { name: /^DNS Fake-IP 模式/ }).click();
  await openDns();
  const advanced = page.getByRole('button', { name: /^高级选项/ });
  await expect(advanced).toHaveAttribute('aria-expanded', 'false');
  await advanced.click();
  await expect(page.getByRole('button', { name: '代理节点 DNS' })).toBeVisible();
  await expect(page.getByText('Fake-IPv4 网段')).toHaveCount(0);
  await expect(page.getByRole('switch')).toHaveCount(0);
  await page.getByRole('textbox', { name: 'Fake-IP 排除域名' }).fill('printer.example.test');
  await page.getByRole('button', { name: '保存', exact: true }).click();
  await openDns();
  await advanced.click();
  await expect(page.getByRole('textbox', { name: 'Fake-IP 排除域名' })).toHaveValue('printer.example.test');
  await page.getByRole('radio', { name: '真实 IP' }).click();
  await expect(page.getByRole('textbox', { name: 'Fake-IP 排除域名' })).toHaveCount(0);
  const save = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] })
    .__uiPolishCalls.find(({ command }) => command === 'gui_apply_dns_config'));
  expect(save?.args).toMatchObject({ input: { expectedDigest: 'dns-0', disabled: false,
    dnsHijack: false, config: { answer: { cidr: '198.19.0.0/16', exclude_domains: ['printer.example.test'] },
      dispatch: [{ server: 'cf' }] },
  } });
  expect((save?.args?.input as { config: { answer: unknown } })?.config.answer).not.toHaveProperty('ipv6_cidr');
});

test('VPN settings open per-app selection directly and return to the same screen', async ({ page }) => {
  await openUiPolishFixture(page, 'settings');
  await page.getByRole('button', { name: /^VPN 与网络/ }).click();
  const apps = page.getByRole('button', { name: /^分应用代理/ });
  await apps.click();
  await expect(page.getByRole('heading', { name: '分应用代理' })).toBeVisible();
  await page.getByRole('button', { name: '返回', exact: true }).click();
  await expect(apps).toBeVisible();
});

for (const ios of [false, true]) {
  test('VPN settings hide desktop controls and sharing details by default ' + (ios ? 'iOS' : 'Android'), async ({ page }) => {
    await openUiPolishFixture(page, 'tun', { ios });
    await expect(page.getByRole('heading', { name: 'VPN 与网络' })).toBeVisible();
    await expect(page.getByRole('button', { name: /^分应用代理/ })).toBeVisible();
    await expect(page.getByRole('switch', { name: '局域网直连' })).toBeVisible();
    await expect(page.getByRole('switch', { name: 'IPv6' })).toBeVisible();
    await expect(page.getByRole('switch', { name: '允许局域网设备共享' })).not.toBeChecked();
    await expect(page.getByRole('switch')).toHaveCount(3);
    await expect(page.getByRole('radio')).toHaveCount(0);
    await expect(page.locator('body')).not.toContainText(/接管|端口|系统代理|TUN|HTTP|7890|127\.0|本机地址/);
    const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
    expect(calls.some(c => ['capture', 'configure', 'lan-address'].includes(String(c.args?.action)))).toBe(false);
  });
}

test('VPN sharing port follows the mobile theme independently of the host', async ({ page }) => {
  await openUiPolishFixture(page, 'tun');
  await page.getByRole('switch', { name: '允许局域网设备共享' }).click();
  const port = page.getByRole('textbox', { name: '端口' });
  await expect(port).toHaveValue('7890');
  for (const theme of ['light', 'dark']) {
    await page.evaluate(theme => {
      document.documentElement.classList.toggle('dark', theme === 'light');
      document.documentElement.dataset.mobileTheme = theme;
    }, theme);
    await expect(port).toHaveCSS('background-color', theme === 'light' ? 'rgb(255, 255, 255)' : 'rgb(30, 30, 34)');
    await expect(port).toHaveCSS('color', theme === 'light' ? 'rgb(0, 0, 0)' : 'rgb(244, 244, 246)');
  }
});

test('Inactive profiles offer selection on home and both rules tabs', async ({ page }) => {
  await openUiPolishFixture(page, 'shell-toast', { profileOrderFixture: 'inactive' });
  const choose = page.getByRole('button', { name: '选择配置', exact: true });
  await expect(page.getByText('尚无启用配置')).toBeVisible();
  await expect(choose).toBeVisible();
  await page.getByRole('button', { name: /^规则 .*条规则/ }).click();
  await expect(page.locator('[data-rules-tab="groups"]')).toHaveAttribute('aria-pressed', 'true');
  await expect(choose).toBeVisible();
  await page.getByText('路由规则', { exact: true }).click();
  await choose.click();
  await expect(page.getByText('测试订阅乙', { exact: true })).toBeVisible();
});

test('VPN sharing validates the port, survives navigation, and returns to loopback', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 680 });
  await openUiPolishFixture(page, 'settings');
  await page.getByRole('button', { name: /^VPN 与网络/ }).click();
  const share = page.getByRole('switch', { name: '允许局域网设备共享' });
  const port = page.getByRole('textbox', { name: '端口' });
  const save = page.getByRole('button', { name: '保存', exact: true });
  await share.click();
  await expect(share).toBeChecked();
  await expect(page.getByText('192.168.1.42')).toBeVisible();
  await expect(port).toHaveValue('7890');
  expect(await page.evaluate(() => document.body.scrollWidth <= innerWidth)).toBe(true);
  await port.fill('65536');
  await expect(save).toBeDisabled();
  await expect(port).toHaveAttribute('aria-invalid', 'true');
  await port.fill('17890');
  await save.click();
  await expect(save).toBeDisabled();
  await page.getByRole('button', { name: '返回', exact: true }).click();
  await page.getByRole('button', { name: /^VPN 与网络/ }).click();
  await expect(port).toHaveValue('17890');
  await page.getByRole('button', { name: '恢复默认端口' }).click();
  await expect(port).toHaveValue('7890');
  await share.click();
  await expect(share).not.toBeChecked();
  await expect(port).toHaveCount(0);
  await expect(page.locator('body')).not.toContainText(/192\.168|端口|7890|0\.0\.0\.0|127\.0/);
  const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
  expect(calls.filter(c => c.command === 'app_config_update').map(c =>
    (c.args?.patch as { systemProxy: { localProxy: unknown } }).systemProxy.localProxy))
    .toEqual([{ host: '0.0.0.0' }, { port: 17890 }, { port: 7890 }, { host: '127.0.0.1' }]);
});

test('VPN sharing rejects failed saves without showing an address', async ({ page }) => {
  await openUiPolishFixture(page, 'tun', { rejectSharing: true });
  const share = page.getByRole('switch', { name: '允许局域网设备共享' });
  await share.click();
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(share).not.toBeChecked();
  await expect(page.getByRole('textbox', { name: '端口' })).toHaveCount(0);
});

test('VPN sharing does not advertise a wildcard as a device address', async ({ page }) => {
  await openUiPolishFixture(page, 'tun', { lanAddress: '' });
  await page.getByRole('switch', { name: '允许局域网设备共享' }).click();
  await expect(page.getByText('请检查 Wi-Fi 连接')).toBeVisible();
  await expect(page.locator('body')).not.toContainText(/0\.0\.0\.0|127\.0\.0\.1/);
});

test('Android kernel keeps rejected plugin details folded and offers a verified catalog download', async ({ page }) => {
  const name = 'znet-kernel-plugin-arm64-v8a-debug.apk';
  await openUiPolishFixture(page, 'client-update', { kernelAsset: name, kernelRejected: true });
  await expect(page.getByText('插件不可用，请查看技术诊断详情。')).toBeVisible();
  await expect(page.getByRole('button', { name: '切换到插件内核' })).toHaveCount(0);
  await expect(page.getByText(/签名|\.apk/)).toHaveCount(0);
  await page.getByRole('button', { name: '检查内核更新' }).click();
  await page.getByRole('button', { name: '下载安装插件' }).click();
  await expect(page.getByText(/请在系统安装器中确认/)).toBeVisible();
  const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
  expect(calls.find(c => c.command === 'mobile_kernel_manager' && c.args?.action === 'install')?.args)
    .toMatchObject({ value: '52', expectedSha256: '1'.repeat(64), channel: 'stable' });
  await page.getByRole('button', { name: '技术诊断详情' }).click();
  await expect(page.getByText('插件签名或兼容性校验失败')).toBeVisible();
  await expect(page.getByText('通过，与主应用证书一致')).toHaveCount(0);
  await expect(page.getByText(name)).toBeVisible();
});

test('ClientUpdateView switches the installed kernel and reports the loaded process', async ({ page }) => {
  await openUiPolishFixture(page, 'client-update', { connected: false, kernelReleaseVersion: '9.9.9' });
  await page.setViewportSize({ width: 360, height: 800 });
  await expect(page.getByText('内置', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: '发布记录' })).toHaveCount(0);
  const details = page.getByRole('button', { name: '技术诊断详情' });
  const debug = page.getByText(/PID |libznet_mobile_runtime|org\.zerodenet|plugin-123|签名校验/);
  await expect(page.getByText('Zero Core v0.0.3-dev.202612121159')).toBeVisible();
  await expect(details).toHaveAttribute('aria-expanded', 'false');
  await expect(debug).toHaveCount(0);
  await page.getByRole('button', { name: '切换到插件内核' }).click();
  await expect(page.getByText('独立插件', { exact: true })).toBeVisible();
  await expect(debug).toHaveCount(0);
  await details.click();
  await expect(details).toHaveAttribute('aria-expanded', 'true');
  await expect(page.getByText('org.zerodenet.znetsink.kernel.debug', { exact: true })).toBeVisible();
  await expect(page.getByText('plugin-123')).toBeVisible();
  await expect(page.getByText('通过，与主应用证书一致')).toBeVisible();
  await expect(page.getByText(/PID 102/)).toBeVisible();
  await expect(page.getByText(/\/data\/app\/plugin:/)).toBeVisible();
  await page.getByRole('button', { name: '切回内置内核' }).click();
  await expect(page.getByText(/PID 101/)).toBeVisible();
  await expect(page.getByText(/bundled.*libznet_mobile_runtime/)).toBeVisible();
  await details.click();
  await expect(debug).toHaveCount(0);
  await page.getByRole('button', { name: '检查内核更新' }).click();
  await expect(page.getByText('暂无适合此设备的插件')).toBeVisible();
  const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
  expect(calls.filter(c => c.command === 'mobile_kernel_manager' && c.args?.action === 'select')).toHaveLength(2);
  expect(calls.some(c => ['kernel_install_version', 'kernel_switch_executable', 'gui_connect', 'gui_tun_enable'].includes(c.command))).toBe(false);
});

test('ClientUpdateView can retry after an unknown JNI result without claiming an installation', async ({ page }) => {
  await openUiPolishFixture(page, 'client-update');
  await expect(page.getByText('内置', { exact: true })).toBeVisible();
  await page.evaluate(() => {
    const host = (window as unknown as { __TAURI_INTERNALS__: { invoke: (name: string, args?: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    let fail = true;
    host.invoke = async (name, args) => {
      if (name === 'mobile_kernel_manager' && fail) {
        fail = false;
        throw new Error('private details');
      }
      return invoke(name, args);
    };
  });
  await page.getByRole('button', { name: '技术诊断详情' }).click();
  const retry = page.getByRole('button', { name: '重新检测' });
  await retry.click();
  await expect(page.getByText('无法确认内核状态，请重新检测')).toBeVisible();
  await expect(page.getByText(/private details|v0.0.3-dev.202612121159/)).toHaveCount(0);
  await retry.click();
  await expect(page.getByText('内置', { exact: true })).toBeVisible();
});

test.describe('Mobile v2 UI Polish, Settings Grouping & DNS Navigation', () => {
  for (const { width, theme, desktopDark } of [
    { width: 360, theme: 'light', desktopDark: true },
    { width: 390, theme: 'dark', desktopDark: false },
  ]) {
    test(`kernel version menu scrolls without contrasting bars (${theme}, ${width}px)`, async ({ page }) => {
      const versions = Array.from({ length: 30 }, (_, i) => `0.0.3-dev.${202612300708 - 10000 * i}`);
      await page.emulateMedia({ reducedMotion: 'reduce' });
      await openUiPolishFixture(page, 'client-update', { ios: true, kernelReleaseVersions: versions });
      await page.setViewportSize({ width, height: 800 });
      await page.evaluate(({ theme, desktopDark }) => {
        document.documentElement.dataset.mobileTheme = theme;
        document.documentElement.classList.toggle('dark', desktopDark);
      }, { theme, desktopDark });

      const trigger = page.getByRole('button', { name: '发布记录', exact: true });
      await expect(trigger).toContainText('最新');
      await trigger.click();
      const menu = page.getByRole('listbox');
      const options = menu.getByRole('option');
      await expect(options).toHaveCount(30);
      await expect(options.first()).toBeInViewport({ ratio: 1 });
      const selected = menu.getByRole('option', { selected: true });
      await expect(selected).toHaveText(`v${versions[0]} · 最新`);
      expect(await selected.evaluate((el) => getComputedStyle(el).backgroundColor))
        .not.toBe(await menu.evaluate((el) => getComputedStyle(el).backgroundColor));

      const viewport = menu.locator('[data-select-viewport]');
      await viewport.hover();
      await page.mouse.wheel(0, 2000);
      await expect(options.last()).toBeInViewport({ ratio: 1 });
      await expect(menu.locator('[data-slot^="select-scroll-"]')).toHaveCount(0);

      const rowBox = (await trigger.locator('..').boundingBox())!;
      const menuBox = (await menu.boundingBox())!;
      expect(menuBox.x).toBeCloseTo(rowBox.x, 0);
      expect(menuBox.width).toBeCloseTo(rowBox.width, 0);
      expect(menuBox.y).toBeGreaterThanOrEqual(16);
      expect(menuBox.y + menuBox.height).toBeLessThan(rowBox.y);

      await options.last().click();
      await expect(menu).toBeHidden();
      await expect(trigger).toContainText(`v${versions[29]}`);
      await expect(trigger).toBeFocused();

      await trigger.press('Enter');
      await expect(selected).toBeInViewport({ ratio: 1 });
      await expect(selected).toHaveText(`v${versions[29]}`);
      await page.keyboard.press('Home');
      await expect(options.first()).toBeInViewport({ ratio: 1 });
      await page.keyboard.press('Escape');
      await expect(menu).toBeHidden();
      await expect(trigger).toBeFocused();
      await expect(trigger).toContainText(`v${versions[29]}`);
    });
  }

  test('a null bootstrap surfaces the contract error in the guide', async ({ page }) => {
    await observeBoot(page);
    await openUiPolishFixture(page, 'shell-toast', { forceGuide: true, nullBootstrap: true });
    await expect.poll(() => bootHistory(page)).toEqual({ calls: 1, committed: false, errors: ['invalid-snapshot'] });
    await expect(page.locator('[data-toast-tone="error"]')).toHaveCount(0);
    expect(await bootHistory(page)).toEqual({ calls: 1, committed: false, errors: ['invalid-snapshot'] });
  });

  for (const [width, step] of [[478, 3], [320, 3], [390, 5]] as const) {
    test(`power guide arrow points at the center from outside the ring (${width}px)`, async ({ page }) => {
      await observeBoot(page);
      await openUiPolishFixture(page, 'shell-toast', { probeFixture: step === 5, forceGuide: true });
      await expect.poll(() => bootHistory(page)).toEqual({ calls: 1, committed: true, errors: [] });
      await page.setViewportSize({ width, height: 826 });
      const tour = page.locator('[data-onboarding-step]');
      for (let i = 1; i < step; i++) {
        await expect(tour).toHaveAttribute('data-onboarding-step', String(i));
        await tour.getByRole('button', { name: '下一步', exact: true }).click();
      }
      await expect(tour).toHaveAttribute('data-onboarding-step', String(step));
      if (step === 3) {
        await expect(tour).toContainText('3 / 3');
        await expect(tour).toContainText('打开开关开始连接');
        await expect(tour.getByRole('button', { name: '去导入配置' })).toBeVisible();
      }
      await expect(tour.locator('svg > circle[fill="none"]')).toBeVisible();
      await expect.poll(() => tour.evaluate((el) => {
        const ring = el.querySelector<SVGCircleElement>('svg > circle[fill="none"]')!;
        const button = document.querySelector('[data-tour-target="power"] button')!.getBoundingClientRect();
        const overlay = ring.ownerSVGElement!.getBoundingClientRect();
        return Math.hypot(overlay.left + ring.cx.baseVal.value - button.left - button.width / 2,
          overlay.top + ring.cy.baseVal.value - button.top - button.height / 2);
      })).toBeLessThan(1);
      const metrics = await tour.evaluate((el) => {
        const ring = el.querySelector<SVGCircleElement>('svg > circle[fill="none"]')!;
        const [line, head] = ring.ownerSVGElement!.querySelectorAll<SVGPathElement>('g > path');
        const start = head.getPointAtLength(0);
        const end = head.getPointAtLength(head.getTotalLength());
        const tip = head.getPointAtLength(head.getTotalLength() / 2);
        const dx = tip.x - (start.x + end.x) / 2;
        const dy = tip.y - (start.y + end.y) / 2;
        const cx = ring.cx.baseVal.value;
        const cy = ring.cy.baseVal.value;
        const gaps = Array.from({ length: 21 }, (_, i) => {
          const p = line.getPointAtLength(line.getTotalLength() * i / 20);
          return Math.hypot(p.x - cx, p.y - cy) - ring.r.baseVal.value;
        });
        return {
          clearance: Math.min(...gaps),
          alignment: (dx * (cx - tip.x) + dy * (cy - tip.y)) /
            (Math.hypot(dx, dy) * Math.hypot(cx - tip.x, cy - tip.y)),
        };
      });
      expect(metrics.clearance).toBeGreaterThan(5);
      expect(metrics.alignment).toBeGreaterThan(0.99);
      expect(await bootHistory(page)).toEqual({ calls: 1, committed: true, errors: [] });
    });
  }

  test('step 2 spotlight follows sibling layout shifts and scrolling without resizing the target', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true, forceGuide: true });
    const tour = page.locator('[data-onboarding-step]');
    for (let step = 1; step < 2; step++) {
      await expect(tour).toHaveAttribute('data-onboarding-step', String(step));
      await tour.getByRole('button', { name: '下一步', exact: true }).click();
    }
    await expect(tour).toHaveAttribute('data-onboarding-step', '2');
    const target = page.locator('[data-tour-target="mode"]');
    const geometry = () => target.evaluate((el) => {
      const target = el.getBoundingClientRect();
      const marker = document.querySelector<SVGRectElement>('[data-tour-spotlight]')!;
      const overlay = marker.ownerSVGElement!.getBoundingClientRect();
      const x = overlay.left + marker.x.baseVal.value;
      const y = overlay.top + marker.y.baseVal.value;
      return {
        y: target.y, height: target.height,
        error: Math.max(...[target.left - x, target.top - y,
          x + marker.width.baseVal.value - target.right,
          y + marker.height.baseVal.value - target.bottom].map((gap) => Math.abs(gap - 6))),
      };
    });
    await expect.poll(async () => (await geometry()).error).toBeLessThan(0.5);
    const initial = await geometry();
    await target.evaluate((el) => {
      const hint = document.createElement('div');
      hint.id = 'fixture-late-hint';
      hint.style.cssText = 'height:45px; flex:none';
      el.before(hint);
      const filler = document.createElement('div');
      filler.style.cssText = 'height:180px;flex:none';
      el.closest('.overflow-y-auto')!.append(filler);
    });
    await expect.poll(async () => (await geometry()).y - initial.y).toBe(45);
    expect((await geometry()).height).toBe(initial.height);
    await expect.poll(async () => (await geometry()).error).toBeLessThan(0.5);
    await target.evaluate((el) => { el.closest('.overflow-y-auto')!.scrollTop += 20; });
    await expect.poll(async () => (await geometry()).y - initial.y).toBe(25);
    await expect.poll(async () => (await geometry()).error).toBeLessThan(0.5);
    await target.evaluate(() => document.querySelector('#fixture-late-hint')!.remove());
    await expect.poll(async () => (await geometry()).error).toBeLessThan(0.5);
  });

  test('Home import card matches the basic profile row and opens from either end', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { forceGuide: true });
    const tour = page.locator('[data-onboarding-step="1"]');
    const card = page.locator('[data-tour-target="profile"]');
    await expect(tour).toContainText('轻点上方卡片');
    await page.setViewportSize({ width: 478, height: 826 });
    await tour.getByRole('button', { name: '跳过', exact: true }).click();
    const entry = card.getByRole('button', { name: '导入配置' });
    await expect(entry).toContainText('暂无配置');
    const sheet = page.locator('[data-profile-add-sheet]');
    for (const width of [320, 478]) {
      await page.setViewportSize({ width, height: 826 });
      await expect(entry).toBeVisible();
      const box = (await entry.boundingBox())!;
      expect(box.width).toBe(width - 32);
      expect(Math.abs(box.height - 72)).toBeLessThan(1);
      expect(await entry.getByText('订阅链接或本地文件').evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
      await entry.click({ position: { x: width === 320 ? 25 : box.width - 40, y: box.height / 2 } });
      await expect(sheet).toBeVisible();
      await page.evaluate(() => window.dispatchEvent(new CustomEvent('mobile:back', { cancelable: true })));
      await expect(sheet).toHaveCount(0);
    }
  });

  test('Nodes uses the same import row as Home without a saved profile', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { forceGuide: true });
    await page.getByRole('button', { name: '跳过', exact: true }).click();
    const entry = page.getByRole('button', { name: '导入配置', exact: true });
    await expect(entry).toContainText('暂无配置');
    const home = (await entry.boundingBox())!;
    await page.getByRole('button', { name: '节点', exact: true }).click();
    await expect(page.getByRole('button', { name: '导入订阅', exact: true })).toBeVisible();
    await expect(entry).toContainText('订阅链接或本地文件');
    await expect(entry).toHaveCSS('height', home.height + 'px');
    await expect(entry).toHaveCSS('width', home.width + 'px');
    await entry.click();
    await expect(page.locator('[data-profile-add-sheet]')).toBeVisible();
  });

  test('first-launch guide stays paused for the clipboard page and resumes on Android Back', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast');
    const tour = page.locator('[data-onboarding-step]');
    const stepOneImport = tour.getByRole('button', { name: '点击配置卡片，前往导入或切换配置' });
    const sheet = page.locator('[data-profile-add-sheet]');
    const readClipboard = page.getByRole('button', { name: '读取剪贴板', exact: true });
    const androidBack = () => page.evaluate(() =>
      window.dispatchEvent(new CustomEvent('mobile:back', { cancelable: true })),
    );
    const openLocalClipboard = async () => {
      await sheet.getByRole('radio', { name: '本地' }).click();
      await sheet.getByRole('button', { name: '从剪贴板 粘贴已复制的链接或配置内容' }).click();
    };

    await expect(tour).toHaveAttribute('data-onboarding-step', '1');
    await stepOneImport.click();
    await openLocalClipboard();

    await expect(tour).toHaveCount(0);
    await expect(readClipboard).toBeVisible();
    await expect(sheet).toHaveCount(0);
    expect(await page.evaluate(() => window.history.state.mobileNavPage)).toBe('import-clipboard');
    expect(await androidBack()).toBe(false);
    await expect(readClipboard).toHaveCount(0);
    await expect(sheet).toHaveCount(0);
    await expect(tour).toHaveAttribute('data-onboarding-step', '1');

    await stepOneImport.click();
    await expect(sheet).toBeVisible();
    expect(await androidBack()).toBe(false);
    await expect(sheet).toHaveCount(0);
    await expect(tour).toHaveAttribute('data-onboarding-step', '1');

    await tour.getByRole('button', { name: '跳过', exact: true }).click();
    const homeImport = page.getByRole('button', { name: '导入配置', exact: true });
    await homeImport.click();
    await openLocalClipboard();
    await expect(readClipboard).toBeVisible();
    expect(await androidBack()).toBe(false);
    await expect(readClipboard).toHaveCount(0);
    await expect(homeImport).toBeVisible();
    await expect(tour).toHaveCount(0);
    await expect(sheet).toHaveCount(0);
  });

  test('first-launch clipboard import keeps explicit reads and resumes the guide after a saved profile', async ({ page }) => {
    // The fixture responds to native clipboard commands; disable the browser fallback as well.
    await page.addInitScript(() => Object.defineProperty(navigator, 'clipboard', { value: undefined }));
    await openUiPolishFixture(page, 'shell-toast');
    await page.evaluate(() => {
      const host = window as unknown as {
        __uiPolishCalls: PolishFixtureCall[];
        __TAURI_INTERNALS__: { invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown> };
      };
      const invoke = host.__TAURI_INTERNALS__.invoke;
      let saved: Record<string, unknown> | undefined;
      let selected = false;
      host.__TAURI_INTERNALS__.invoke = async (command, args) => {
        if (command === 'proxy_config_import') {
          host.__uiPolishCalls.push({ command, args });
          const input = args?.input as { name: string; content: string };
          saved = {
            id: 'clipboard-fixture-profile', revision: 1, name: input.name, format: 'zero', active: false,
            createdAtUnixMs: 0, updatedAtUnixMs: 0, content: JSON.parse(input.content),
          };
          return [saved, null];
        }
        if (command === 'proxy_config_set_active' && saved && args?.id === saved.id) {
          host.__uiPolishCalls.push({ command, args });
          selected = true;
          return { trigger: 'switch-config', profileId: saved.id, status: 'not-submitted' };
        }
        if (command === 'app_config_get' && saved && selected) return { ...await invoke(command, args) as object, activeProxyConfigId: saved.id, selectionGeneration: 1 };
        if (command === 'proxy_config_get' && saved && args?.id === saved.id) return saved;
        if (command === 'proxy_config_list' && saved) return [saved];
        return invoke(command, args);
      };
    });

    const tour = page.locator('[data-onboarding-step]');
    const sheet = page.locator('[data-profile-add-sheet]');
    const profileCard = page.locator('[data-tour-target="profile"]');
    const emptyHeight = (await profileCard.boundingBox())!.height;
    await tour.getByRole('button', { name: '点击配置卡片，前往导入或切换配置' }).click();
    await sheet.getByRole('radio', { name: '本地' }).click();
    await sheet.getByRole('button', { name: /^从剪贴板/ }).click();
    const read = page.getByRole('button', { name: /^(重新)?读取剪贴板$/ });
    const submit = page.getByRole('button', { name: '导入配置', exact: true });
    const alert = page.getByRole('alert');
    const calls = () => page.evaluate(
      () => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls,
    );
    const readFixture = async (result: { status: 'ok' | 'empty' | 'denied'; text: string; reason?: string }) => {
      await read.click();
      await page.waitForFunction(() => typeof (window as any).__finishFixturePaste === 'function');
      await page.evaluate((value) => {
        const w = window as any;
        const finish = w.__finishFixturePaste;
        delete w.__finishFixturePaste;
        finish(value);
      }, result);
      await expect(read).toBeEnabled();
    };

    await expect(read).toBeVisible();
    expect((await calls()).filter(({ command }) => command === 'platform_clipboard_read')).toEqual([]);
    await readFixture({ status: 'empty', text: '' });
    await expect(alert).toContainText('剪贴板为空');
    await expect(read).toHaveAccessibleName('重新读取剪贴板');
    await expect(submit).toBeDisabled();
    await readFixture({ status: 'denied', text: '', reason: 'clipboard-read-failed' });
    await expect(alert).toContainText('系统限制了剪贴板读取');
    await expect(submit).toBeDisabled();
    await readFixture({ status: 'ok', text: 'not a configuration' });
    await expect(alert).toContainText('未识别到配置，请重新复制完整链接或配置内容');
    await expect(submit).toBeDisabled();
    const marker = 'clipboard-fixture-value';
    await readFixture({ status: 'ok', text: `https://example.com/sub?token=${marker}` });
    await expect(page.getByText('https://example.com/sub/••••?token=••••', { exact: true })).toBeVisible();
    await expect(page.getByText(marker)).toHaveCount(0);
    expect(await page.evaluate(() => JSON.stringify(window.history.state))).not.toContain(marker);
    await expect(submit).toBeEnabled();
    await readFixture({ status: 'ok', text: 'proxies: []\nproxy-groups: []\nrules: []' });
    await expect(page.getByText(/已识别：Clash YAML/)).toBeVisible();
    await expect(submit).toBeEnabled();
    const content = JSON.stringify({ outbounds: [{ tag: marker, protocol: { type: 'socks', server: 'example.test', port: 1080 } }] });
    await readFixture({ status: 'ok', text: content });
    await expect(page.getByText(/已识别：Zero JSON/)).toBeVisible();
    await expect(tour).toHaveCount(0);
    expect(await page.evaluate(() => JSON.stringify(window.history.state))).not.toContain(marker);

    await expect(page.getByRole('combobox', { name: 'DNS 来源' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'DNS 来源' })).toHaveCount(0);
    await expect(page.getByText('DNS 来源')).toHaveCount(0);
    await submit.click();
    await expect(tour).toHaveAttribute('data-onboarding-mode', 'interactive');
    await expect(tour).toHaveAttribute('data-onboarding-step', '2');
    await expect(page.locator('[data-home-profile-jump]')).toBeVisible();
    expect((await profileCard.boundingBox())!.height).toBe(emptyHeight);
    await expect(read).toHaveCount(0);
    expect((await calls()).filter(({ command }) => command === 'proxy_config_import')).toEqual([
      { command: 'proxy_config_import', args: { input: {
        name: '剪贴板配置', content, activate: false, preserveRules: true,
      } } },
    ]);
    expect((await calls()).filter(({ command }) => command === 'proxy_config_set_active')).toEqual([
      { command: 'proxy_config_set_active', args: { id: 'clipboard-fixture-profile', operationId: expect.stringMatching(/^[0-9a-f]{32}$/), guard: {
        expectedActiveId: null, expectedSelectionGeneration: 0, expectedRevision: 1,
      } } },
    ]);
  });

  test('ProfileAddSheet active blue ring follows user selection cleanly across remote & local cards', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await openUiPolishFixture(page, 'add-sheet');

    // Under reduced motion, sheet content and overlay must settle immediately with animation: none and opacity: 1
    // and mobile Sheet.Content must NOT steal focus onto the inner "远程" segmented button.
    const sheetState = await page.evaluate(() => {
      const content = document.querySelector('[data-slot="sheet-content"]');
      const overlay = document.querySelector('[data-slot="sheet-overlay"]');
      const active = document.activeElement;
      return {
        contentAnim: content ? getComputedStyle(content).animationName : null,
        overlayAnim: overlay ? getComputedStyle(overlay).animationName : null,
        overlayOpacity: overlay ? getComputedStyle(overlay).opacity : null,
        activeSlot: active?.getAttribute('data-slot') ?? null,
        activeText: active?.textContent?.trim() ?? null,
      };
    });
    expect(sheetState.contentAnim).toBe('none');
    expect(sheetState.overlayAnim).toBe('none');
    expect(sheetState.overlayOpacity).toBe('1');
    expect(sheetState.activeText).not.toBe('远程');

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

    // Manual "使用代理拉取订阅" toggle is removed on mobile (host auto-falls back)
    await expect(page.getByText('使用代理拉取订阅')).toHaveCount(0);

    // Click "高级选项" -> ring transfers cleanly
    await page.getByRole('button', { name: /高级选项/ }).click();
    await expect(activeCards).toHaveCount(1);
    await expect(activeCards.first()).toContainText('高级选项');

    // Switch to "本地" tab -> entry list has no active card ring by default; local cards remain activatable
    await page.getByRole('radio', { name: '本地' }).click();
    await expect(activeCards).toHaveCount(0);
    await expect(page.getByRole('button', { name: /从文件导入/ })).toBeVisible();
    await page.getByRole('button', { name: /高级选项/ }).click();
    await expect(page.getByText(/DNS 来源|优先使用配置自带 DNS/)).toHaveCount(0);
    await expect(page.getByRole('combobox', { name: 'DNS 来源' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'DNS 来源' })).toHaveCount(0);

    // Click local "名称" card -> ring activates cleanly
    await page.locator('#profile-add-local-name').click();
    await expect(activeCards).toHaveCount(1);
    await expect(activeCards.first()).toContainText('名称');
  });

  for (const view of ['add-sheet', 'import-link'] as const) {
    test(`${view}: manual input clears empty clipboard feedback and wins against a late paste`, async ({ page }) => {
      await openUiPolishFixture(page, view);
      const addSheet = view === 'add-sheet';
      const source = page.locator(addSheet ? '#profile-add-remote-source' : '#mobile-import-sub-url');
      const paste = page.getByRole('button', {
        name: addSheet ? '从剪贴板粘贴' : '从剪贴板粘贴订阅地址', exact: true,
      });
      const warning = page.getByText('剪贴板为空，请先复制订阅链接或配置内容。', { exact: true });
      const manual = 'https://example.com/new-subscription';
      const finishPaste = async (status: 'empty' | 'ok', text = '') => {
        await page.waitForFunction(() => typeof (window as any).__finishFixturePaste === 'function');
        await page.evaluate(([resultStatus, value]) => {
          const w = window as any;
          const finish = w.__finishFixturePaste;
          delete w.__finishFixturePaste;
          finish({ status: resultStatus, text: value });
        }, [status, text]);
      };

      if (addSheet) {
        // Observe each frame through the banner, editing, tab changes and a rejected submit.
        await page.locator('[data-profile-add-sheet]').evaluate(async (el) => {
          await Promise.allSettled(el.getAnimations().map((animation) => animation.finished));
        });
        await page.evaluate(() => {
          const w = window as any;
          w.__sheetFrames = [];
          const frame = () => {
            const sheet = document.querySelector('[data-profile-add-sheet]');
            const bounds = sheet?.getBoundingClientRect();
            w.__sheetFrames.push(bounds ? [bounds.y, bounds.height, Number(getComputedStyle(sheet!).opacity)] : []);
            w.__sheetRaf = requestAnimationFrame(frame);
          };
          frame();
        });
      }

      await paste.click();
      await finishPaste('empty');
      await expect(warning).toBeVisible();
      await source.fill(manual);
      await expect(warning).toHaveCount(0);

      await paste.click();
      const edited = `${manual}-edited`;
      await source.fill(edited);
      await finishPaste('ok', 'https://example.com/obsolete');
      await expect(source).toHaveValue(edited);
      await expect(warning).toHaveCount(0);

      if (addSheet) {
        const add = page.getByRole('button', { name: '导入订阅', exact: true });
        await add.click();
        const error = page.getByRole('dialog', { name: '导入订阅失败' });
        await expect(error).toContainText('保存结果未确认，请先核对配置列表。');
        await expect(page.locator('[data-profile-add-sheet] [role=alert]')).toHaveCount(0);
        await expect(page.getByText('测试拒绝添加配置')).toHaveCount(0);
        await error.getByRole('button', { name: '稍后' }).click();
        await page.getByRole('radio', { name: '本地' }).click();
        await expect(page.getByRole('alert')).toHaveCount(0);
        await page.getByRole('radio', { name: '远程' }).click();
        await expect(source).toHaveValue(edited);
        const samples: number[][] = await page.evaluate(() => {
          const w = window as any;
          cancelAnimationFrame(w.__sheetRaf);
          return w.__sheetFrames;
        });
        expect(samples.length).toBeGreaterThan(3);
        expect(samples).toEqual(samples.map(() => samples[0]));
        expect(samples[0][2]).toBe(1);
      }
    });
  }

  test('ProfileAddSheet drops the old file and autogenerated name when a replacement cannot be read', async ({ page }) => {
    await openUiPolishFixture(page, 'add-sheet');
    await page.getByRole('radio', { name: '本地' }).click();
    const file = page.locator('[data-profile-add-sheet] input[type=file]');
    await file.setInputFiles({ name: 'first.yaml', mimeType: 'text/yaml', buffer: Buffer.from('test: true') });
    await expect(page.getByText(/已选：first\.yaml/)).toBeVisible();
    await expect(page.locator('#profile-add-local-name')).toHaveValue('first');
    await page.evaluate(() => {
      const read = File.prototype.text;
      File.prototype.text = function () {
        return this.name === 'bad.yaml' ? Promise.reject(new Error('read failed')) : read.call(this);
      };
    });
    await file.setInputFiles({ name: 'bad.yaml', mimeType: 'text/yaml', buffer: Buffer.from('bad') });
    await expect(page.getByRole('alert')).toHaveText('读取本地文件失败，请重新选择文件。');
    await expect(page.getByText(/已选：first\.yaml/)).toHaveCount(0);
    await expect(page.getByRole('button', { name: '添加所选文件' })).toHaveCount(0);
    await expect(page.locator('#profile-add-local-name')).toHaveValue('');
  });

  test('ProfileAddSheet keeps the old file on cancel and rejects non-target binary files', async ({ page }) => {
    await openUiPolishFixture(page, 'add-sheet');
    await page.getByRole('radio', { name: '本地' }).click();
    const file = page.locator('[data-profile-add-sheet] input[type=file]');
    await expect(file).toHaveAttribute('accept', /\.yaml,\.yml,\.json,\.txt/);
    await expect(file).toHaveAttribute('accept', /application\/octet-stream/);
    for (const name of ['first.yaml', 'second.yml', 'third.json', 'fourth.txt']) {
      await file.setInputFiles({ name, mimeType: 'application/octet-stream', buffer: Buffer.from('proxies: []\n') });
      await expect(page.getByText(new RegExp(`已选：${name.replaceAll('.', '\\.')}`))).toBeVisible();
    }
    await file.setInputFiles([]);
    await expect(page.getByText(/已选：fourth\.txt/)).toBeVisible();
    await file.setInputFiles({ name: 'bad.png', mimeType: 'image/png', buffer: Buffer.from([0x89, 0x50, 0x4e, 0x47]) });
    await expect(page.getByText('仅支持 YAML、JSON 或 TXT 配置文件')).toBeVisible();
    await expect(page.getByText(/已选：/)).toHaveCount(0);
    await file.setInputFiles({ name: 'first.yaml', mimeType: 'application/octet-stream', buffer: Buffer.from('proxies: []\n') });
    await file.setInputFiles({ name: 'bad.yaml', mimeType: 'application/octet-stream', buffer: Buffer.from([0, 1, 2, 3]) });
    await expect(page.getByText('仅支持 UTF-8 文本配置文件')).toBeVisible();
    await expect(page.getByText(/已选：/)).toHaveCount(0);
  });

  test('ProfileAddSheet follows viewport resize without a second height transition', async ({ page }) => {
    await openUiPolishFixture(page, 'add-sheet');
    const sheet = page.locator('[data-profile-add-sheet]');
    await sheet.evaluate(async (el) => {
      await Promise.allSettled(el.getAnimations().map((animation) => animation.finished));
    });
    for (const height of [550, 844]) {
      await page.setViewportSize({ width: 390, height });
      const sizes = await sheet.evaluate(async (el) => {
        const samples = [];
        for (let i = 0; i < 5; i++) {
          await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
          samples.push({ vh: innerHeight, height: el.getBoundingClientRect().height });
        }
        return samples;
      });
      for (const sample of sizes) {
        expect(sample.vh).toBe(height);
        expect(Math.abs(sample.height - 0.88 * height)).toBeLessThan(1);
      }
    }
  });

  test('SettingsView groups Logs under Tools and opens DNS through Advanced Settings', async ({ page }) => {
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

    const dns = page.getByRole('button', { name: /^DNS Fake-IP 模式/ });
    const apps = page.getByRole('button', { name: /^分应用代理/ });
    const exitProxy = page.getByRole('button', { name: /^静态出口代理/ });
    await expect(exitProxy).toHaveCount(0);
    await expect(apps).toHaveCount(0);
    await expect(dns).toHaveCount(0);
    await page.getByRole('button', { name: /高级设置/ }).click();
    await expect(page.getByRole('heading', { name: '高级设置' })).toBeVisible();
    await expect(page.getByRole('switch')).toHaveCount(1);
    const lookup = page.getByRole('switch', { name: '首页出口 IP 检测' });
    await expect(lookup).toBeChecked();
    await lookup.click();
    await expect(lookup).not.toBeChecked();
    await expect(page.getByText(/MTU|自定义绕过|嗅探/)).toHaveCount(0);
    await dns.click();
    await expect(page.getByRole('heading', { name: 'DNS', exact: true })).toBeVisible();
    const back = page.getByRole('button', { name: '返回', exact: true });
    await back.click();
    await expect(dns).toBeVisible();
    await expect(apps).toHaveCount(0);
    await exitProxy.click();
    await expect(page.getByRole('heading', { name: '静态出口代理' })).toBeVisible();
    await back.click();
    await expect(exitProxy).toBeVisible();
    await back.click();
    await expect(page.getByRole('button', { name: /高级设置/ })).toBeVisible();

    const calls = await page.evaluate(
      () => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls,
    );
    expect(calls.some(({ command }) => command === 'app_config_apply_tun')).toBe(false);
  });

  test('TunDetailView hides redundant status rows and syncs clientEdits dualStack', async ({ page }) => {
    await openUiPolishFixture(page, 'tun', { dualStackOverride: false });

    await expect(page.getByText('MTU 与绕过规则')).toHaveCount(0);
    await expect(page.getByText(/^(协议栈|接口模式|IPv4|接管范围)$/)).toHaveCount(0);
    await expect(page.getByText('IPv6', { exact: true })).toHaveCount(1);

    // IPv6 toggle reflects clientEdits["tun.dualStack"] = false
    const ipv6Switch = page.getByRole('switch', { name: /IPv6/ });
    await expect(ipv6Switch).toHaveAttribute('aria-checked', 'false');
  });

  test('Group lightning probes only its members while collapsed and keeps the detail action separate', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    const toast = page.locator('[data-slot="mobile-status-toast"]');
    await expect(toast).toHaveCount(0);
    const probe = page.getByRole('button', { name: '测速分组 亚太自动' });
    await probe.click();
    const running = page.getByRole('button', { name: /亚太自动 测速中/ });
    await expect(running.locator('circle[stroke-dashoffset]')).toBeVisible();
    await expect(page.getByRole('button', { name: '全部测速' })).toBeDisabled();
    await expect(page.getByRole('button', { name: '测速分组 美国优选' })).toBeDisabled();
    await expect(running).toHaveAccessibleName('亚太自动 测速中，已完成 50%');
    expect(await toast.count()).toBe(0);
    await expect(toast).toContainText('测速完成 · 2/2 可用');
    await expect(probe).toBeEnabled();
    await expect(page.getByRole('button', { name: '展开分组 亚太自动' })).toBeVisible();
    const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
    expect(calls.filter(c => c.command === 'gui_probe_job_start').map(c => c.args?.request))
      .toEqual([expect.objectContaining({ targetTags: ['HK-01', 'SG-01'] })]);
  });

  test('Node disclosures reverse in place, preserve expanded groups and respect reduced motion', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true, gridFixture: 'groups' });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    const first = page.getByRole('button', { name: /^(展开|收起)分组 节点选择$/ });
    const profile = page.getByRole('button', { name: /^(展开|收起) 星河网络$/ });
    const tiles = page.locator('[data-node-tile]');
    await expect(tiles).toHaveCount(12);
    const reversal = await first.evaluate(async (trigger: HTMLButtonElement) => {
      const panel = document.getElementById(trigger.getAttribute('aria-controls')!)!;
      const full = panel.offsetHeight;
      const initial = panel.getAnimations().length;
      trigger.click();
      await new Promise(requestAnimationFrame);
      const closing = panel.getAnimations()[0];
      closing.pause();
      closing.currentTime = Number(closing.effect!.getTiming().duration) / 2;
      const middle = panel.offsetHeight;
      const inert = panel.inert;
      trigger.click();
      await new Promise(requestAnimationFrame);
      const opening = panel.getAnimations()[0];
      opening.pause();
      opening.currentTime = 0;
      const restart = panel.offsetHeight;
      opening.play();
      return { full, initial, middle, inert, restart };
    });
    expect(reversal.initial).toBe(0);
    expect(reversal.inert).toBe(true);
    expect(reversal.middle).toBeGreaterThan(0);
    expect(reversal.middle).toBeLessThan(reversal.full);
    expect(Math.abs(reversal.middle - reversal.restart)).toBeLessThanOrEqual(1);
    await expect(first).toHaveAttribute('aria-expanded', 'true');
    await first.click();
    await expect(tiles).toHaveCount(0);
    await page.getByRole('button', { name: '展开分组 亚洲优选' }).click();
    await expect(tiles).toHaveCount(8);
    await profile.click();
    await expect(tiles).toHaveCount(0);
    await profile.click();
    await expect(tiles).toHaveCount(8);
    await expect(first).toHaveAttribute('aria-expanded', 'false');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await first.click();
    await expect(tiles).toHaveCount(20);
    expect(await first.evaluate(el => document.getElementById(el.getAttribute('aria-controls')!)!.getAnimations().length)).toBe(0);
  });

  test('Inactive profile uses saved group order and keeps ungrouped nodes selectable without activation', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { profileOrderFixture: true });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    const cards = page.locator('[data-profile-card]');
    const current = cards.nth(1);
    const activeChoice = current.locator('[data-node-tile][aria-pressed="true"]');
    const before = await activeChoice.getAttribute('title');
    await page.getByRole('button', { name: '预选节点：测试订阅甲' }).click();
    const preview = cards.first();
    await expect(preview).toHaveAttribute('data-profile-card', 'order-1');
    await expect(preview).toContainText('路由未就绪');
    await expect(preview.getByRole('button', { name: '切换到此配置' })).toHaveCount(0);
    await expect(current).toContainText('当前 ·');
    const headers = preview.locator('button[aria-label*="分组 "]');
    await expect(headers).toHaveCount(3);
    await expect(headers.nth(0)).toHaveAttribute('aria-label', '收起分组 p2');
    await expect(headers.nth(1)).toHaveAttribute('aria-label', '展开分组 p1');
    const tiles = preview.locator('[data-node-tile]');
    await expect(tiles).toHaveCount(4);
    expect(await tiles.evaluateAll(rows => rows.map(row => row.getAttribute('title')))).toEqual([
      'GAMMA-03', 'p1', 'ALPHA-01', 'ZETA-06',
    ]);
    await expect(tiles.nth(1)).toBeDisabled();
    await tiles.last().click();
    await expect(tiles.last()).toHaveAttribute('aria-pressed', 'true');
    await headers.nth(1).click();
    await expect(tiles).toHaveCount(7);
    await tiles.nth(3).click();
    await expect(tiles.nth(3)).toHaveAttribute('aria-pressed', 'true');
    await expect(current).toContainText('当前 ·');
    await current.getByRole('button', { name: '返回当前配置：测试订阅乙' }).click();
    await expect(current).toHaveAttribute('aria-label', '当前配置 测试订阅乙');
    expect(await activeChoice.getAttribute('title')).toBe(before);
  });

  test('Incremental subscription receipts keep host order before and after full reads', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { profileOrderFixture: 'imports' });
    type Fixture = Window & { __probePerfFixture: { app: typeof import('../../src/lib/features/mobile-v2/state.svelte').mobileApp } };
    const nodes = page.getByRole('button', { name: '节点', exact: true });
    const cards = page.locator('[data-profile-card]');
    const order = () => cards.evaluateAll(rows => rows.map(row => row.getAttribute('data-profile-card')).join(''));
    const current = (id: string) => expect(page.locator(`[data-profile-card="${id}"]`)).toHaveAttribute('aria-label', `当前配置 ${id}`);
    await nodes.click();
    const receipts = [];
    for (const id of 'ABCD') {
      expect(await page.evaluate(id => (window as unknown as Fixture).__probePerfFixture.app.importSubscriptionLink(
        `https://example.invalid/${id}`, id), id)).toBe(true);
      receipts.push(await order());
      // A full read after B, then only single-row receipts for C and D.
      if (id === 'B') await page.evaluate(() => (window as unknown as Fixture).__probePerfFixture.app.refreshAll());
    }
    await current('A');
    expect.soft(receipts).toEqual(['A', 'AB', 'ABC', 'ABCD']);
    await page.getByRole('button', { name: '刷新订阅 B' }).click();
    await expect(page.locator('[data-slot="mobile-status-toast"]')).toContainText('订阅更新成功');
    await current('A');
    expect.soft(await order()).toBe('ABCD');
    await page.getByRole('button', { name: '预选节点：C' }).click();
    await expect(page.getByRole('button', { name: '返回当前配置：A' })).toBeVisible();
    expect.soft(await order()).toBe('ABCD');
    await page.getByRole('button', { name: '切换到此配置' }).click();
    await current('C');
    expect(await order()).toBe('ABCD');
    await page.getByRole('button', { name: '刷新订阅 C' }).click();
    await expect(page.locator('[data-slot="mobile-status-toast"]')).toContainText('订阅更新成功');
    expect(await order()).toBe('ABCD');
    await page.goto('/mobile-v2-ui-polish.html?view=shell-toast&cold-start');
    await expect(page.locator('[data-fixture-ready="true"]')).toBeVisible();
    await nodes.click();
    await current('C');
    expect(await order()).toBe('ABCD');
    expect(await page.evaluate(() => (window as unknown as Fixture).__probePerfFixture.app.deleteProfile('B'))).toBe(true);
    await current('C');
    expect(await order()).toBe('ACD');
  });

  test('Node profile cards keep persisted order through activation, expansion, refresh and re-entry', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { profileOrderFixture: true });
    await page.setViewportSize({ width: 390, height: 520 });
    await page.getByRole('button', { name: '节点', exact: true }).click();

    const cards = page.locator('[data-profile-card]');
    const order = ['order-1', 'order-2', 'order-3', 'order-4'];
    const cardOrder = () => cards.evaluateAll(els => els.map(el => el.getAttribute('data-profile-card')));
    const expectOrder = async () => expect(await cardOrder()).toEqual(order);
    const currentBadges = () => page.locator('[data-profile-card]').getByText('当前', { exact: true });
    const expectCurrent = async (id: string, name: string) => {
      const card = page.locator(`[data-profile-card="${id}"]`);
      await expect(card).toHaveAttribute('aria-label', `当前配置 ${name}`);
      await expect(card).toHaveClass(/shadow-\(--m-card-current-shadow\)/);
      await expect(currentBadges()).toHaveCount(1);
      await expect(currentBadges()).toHaveText('当前');
    };

    await expectOrder();
    await expectCurrent('order-2', '测试订阅乙');

    const tiles = page.locator('[data-node-tile]');
    await expect(tiles).toHaveCount(6);
    await page.getByRole('button', { name: '收起 测试订阅乙' }).click();
    await expect(tiles).toHaveCount(0);
    await expectOrder();
    await page.getByRole('button', { name: '展开 测试订阅乙' }).click();
    await expect(tiles).toHaveCount(6);
    await expectOrder();

    const switchTo = async (id: string, name: string, previousId: string, previousName: string) => {
      await page.getByRole('button', { name: `预选节点：${name}` }).click();
      await expect(page.locator(`[data-profile-card="${id}"]`)).toHaveAttribute('aria-label', `预选配置 ${name}`);
      await expect(page.locator(`[data-profile-card="${previousId}"]`)).toContainText('当前 ·');
      await expect(page.getByRole('button', { name: `返回当前配置：${previousName}` })).toBeVisible();
      await expect(currentBadges()).toHaveCount(0);
      await expectOrder();
      await page.locator(`[data-profile-card="${id}"]`).getByRole('button', { name: '切换到此配置' }).click();
      await expect(page.locator(`[data-profile-card="${id}"]`)).toHaveAttribute('aria-label', `当前配置 ${name}`);
      await expectOrder();
      await expectCurrent(id, name);
      await expect(page.locator('[data-node-tile]')).toHaveCount(6);
    };

    await switchTo('order-3', '测试订阅丙', 'order-2', '测试订阅乙');

    const scroller = page.locator('[data-profile-card]').first().locator('xpath=ancestor::div[contains(@class,"overflow-y-auto")][1]');
    await scroller.evaluate(el => { el.scrollTop = el.scrollHeight; });
    expect(await scroller.evaluate(el => el.scrollTop)).toBeGreaterThan(0);
    await switchTo('order-4', '测试订阅丁', 'order-3', '测试订阅丙');
    expect(await scroller.evaluate(el => el.scrollTop)).toBeGreaterThan(0);

    await page.getByRole('button', { name: '刷新订阅 测试订阅丁' }).click();
    await expect(page.locator('[data-slot="mobile-status-toast"]')).toContainText('订阅更新成功');
    await expectOrder();
    await expectCurrent('order-4', '测试订阅丁');

    await page.getByRole('button', { name: '首页', exact: true }).click();
    await page.getByRole('button', { name: '节点', exact: true }).click();
    await expectOrder();
    await expectCurrent('order-4', '测试订阅丁');
  });

  for (const gridFixture of ['group', 'flat'] as const) {
    test('Node grid shows all targets in two aligned columns: ' + gridFixture, async ({ page }) => {
      await openUiPolishFixture(page, 'shell-toast', { probeFixture: true, gridFixture });
      await page.getByRole('button', { name: '节点', exact: true }).click();
      const tiles = page.locator('[data-node-tile]');
      await expect(tiles).toHaveCount(12);
      await expect(page.getByText(/^查看全部/)).toHaveCount(0);
      for (const width of [320, 390]) {
        await page.setViewportSize({ width, height: 844 });
        const boxes = await tiles.evaluateAll(items => items.map(item => {
          const { x, y, width, height } = item.getBoundingClientRect();
          return { x, y, width, height, overflow: item.scrollWidth > item.clientWidth };
        }));
        expect(boxes[1].x).toBeGreaterThan(boxes[0].x + boxes[0].width);
        boxes.forEach((box, i) => {
          expect(box.x).toBe(boxes[i % 2].x);
          expect(box.width).toBe(boxes[0].width);
          expect(box.height).toBe(boxes[0].height);
          expect(box.y).toBe(boxes[i - i % 2].y);
          expect(box.overflow).toBe(false);
        });
        const longName = tiles.filter({ hasText: 'UnitedKingdomLondonPremiumLine' });
        await expect(longName.getByText('-11', { exact: true })).toBeVisible();
      }
      if (gridFixture === 'group') {
        await expect(tiles.first()).toHaveAttribute('aria-pressed', 'true');
        await expect(tiles.last()).toContainText('超时');
        await page.getByRole('button', { name: '收起分组 节点选择' }).click();
        await expect(tiles).toHaveCount(0);
        await page.getByRole('button', { name: '展开分组 节点选择' }).click();
        await expect(tiles).toHaveCount(12);
      } else {
        await expect(page.getByRole('button', { name: /^测速分组/ })).toHaveCount(0);
        await page.getByRole('button', { name: '全部测速' }).click();
        await expect(page.getByText('测速完成 · 12/12 可用')).toBeVisible();
      }
    });
  }

  test('Subscription icons use the name initial when absent, broken or disabled', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true, subscriptionAvatars: true });
    const avatars = page.locator('[data-profile-avatar]');
    await expect(avatars.first()).toHaveText('星');
    await page.getByRole('button', { name: '节点', exact: true }).click();
    await expect(avatars).toHaveText(['星', 'O', '', '北']);
    await avatars.nth(2).locator('img').evaluate((img: HTMLImageElement) => img.decode());
    await page.getByRole('button', { name: '收起 星河网络' }).click();
    await page.getByRole('button', { name: '更多操作：星河网络' }).click();
    await page.getByText('编辑名称或链接').click();
    await page.getByRole('button', { name: /^高级选项/ }).click();
    await expect(page.getByText('关闭或获取失败时，显示订阅名称的首字')).toBeVisible();
  });

  test('Subscription import describes the name initial fallback', async ({ page }) => {
    await openUiPolishFixture(page, 'add-sheet');
    await page.getByRole('button', { name: /^高级选项/ }).click();
    await expect(page.getByText('关闭或获取失败时，显示订阅名称的首字')).toBeVisible();
  });

  test('Full node probe fills the header ring by completed targets and only toasts the result', async ({ page }) => {
    const nextPoll = await controlProbePolls(page);
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    const button = page.locator('header [data-tour-target="node-probe"]');
    const toast = page.locator('[data-slot="mobile-status-toast"]');
    await expect(button).toHaveAccessibleName('全部测速');
    // Let unrelated startup notifications finish before observing the probe.
    await expect(toast).toHaveCount(0);
    await button.click();
    await expect(button).toBeDisabled();
    await expect(button).toHaveAccessibleName('测速中，已完成 0%');
    const arc = button.locator('circle[stroke-dashoffset]');
    await expect(arc).toHaveAttribute('stroke-dashoffset', '100');
    expect(await toast.count()).toBe(0);
    await nextPoll();
    await expect(button).toHaveAccessibleName('测速中，已完成 33%');
    expect(Number(await arc.getAttribute('stroke-dashoffset'))).toBeCloseTo(200 / 3);
    expect(await toast.count()).toBe(0);
    await nextPoll();
    await expect(toast).toHaveAttribute('data-toast-state', 'completed');
    await expect(toast).toContainText('测速完成 · 3/3 可用');
    await expect(button).toBeEnabled();
    await expect(button).toHaveAccessibleName('全部测速');
    await expect(arc).toHaveCount(0);
  });

  test('Remote import advanced options omit node filter, reload, DNS source and decryption fields', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    await page.locator('header').first().getByRole('button', { name: '导入订阅' }).click();
    const sheet = page.locator('[data-profile-add-sheet]');
    await sheet.locator('#profile-add-remote-source').fill('https://example.invalid/sub');
    await sheet.getByRole('button', { name: /高级选项/ }).click();
    await expect(sheet.locator('#profile-add-website-url')).toBeVisible();
    await expect(sheet.getByText('节点过滤', { exact: true })).toHaveCount(0);
    await expect(sheet.locator('#profile-add-node-filter')).toHaveCount(0);
    await expect(sheet.getByText('更新后重新加载', { exact: true })).toHaveCount(0);
    await expect(sheet.getByRole('switch', { name: '更新后重新加载' })).toHaveCount(0);
    await expect(sheet.getByRole('switch', { name: '保留订阅自带分流规则' })).toBeVisible();
    await expect(sheet.getByText(/DNS 来源|优先使用配置自带 DNS/)).toHaveCount(0);
    await expect(sheet.getByRole('combobox', { name: 'DNS 来源' })).toHaveCount(0);
    await expect(sheet.getByRole('button', { name: 'DNS 来源' })).toHaveCount(0);
    await expect(sheet.getByText('解密密码')).toHaveCount(0);
    await expect(sheet.getByPlaceholder('留空表示未加密')).toHaveCount(0);
    await expect(sheet.locator('input[type="password"]')).toHaveCount(0);
  });

  test('Subscription detail advanced options omit node filter and reload switch', async ({ page }) => {
    await mobileDetail(page, { nodeCount: 1 });
    await page.getByRole('button', { name: /高级选项/ }).click();
    await expect(page.locator('#profile-detail-website-url')).toBeVisible();
    await expect(page.getByText('节点过滤', { exact: true })).toHaveCount(0);
    await expect(page.locator('#profile-detail-node-filter')).toHaveCount(0);
    await expect(page.getByText('更新后重新加载', { exact: true })).toHaveCount(0);
    await expect(page.getByRole('switch', { name: '更新后重新加载' })).toHaveCount(0);
  });

  test('Nodes header keeps import beside More and offers display settings and search', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    const header = page.locator('header').first();
    const more = header.getByRole('button', { name: '更多', exact: true });
    await page.setViewportSize({ width: 320, height: 720 });
    await expect(header.getByRole('button')).toHaveCount(3);
    const add = header.getByRole('button', { name: '导入订阅' });
    await expect(add).toBeVisible();
    await expect(more).toHaveAttribute('aria-expanded', 'false');
    await more.click();
    const menu = page.getByRole('menu', { name: '更多操作' });
    await expect(menu.getByRole('menuitem')).toHaveCount(5);
    await expect(menu.getByRole('menuitem').first()).toHaveAccessibleName('搜索节点');
    for (const name of ['节点排序', '节点布局', '节点尺寸', '节点图标样式', '搜索节点']) {
      await expect(menu.getByRole('menuitem', { name })).toBeVisible();
    }
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await add.click();
    const sheet = page.locator('[data-profile-add-sheet]');
    await expect(sheet.locator('#profile-add-remote-source')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(sheet).toHaveCount(0);
    await more.click();
    await menu.getByRole('menuitem', { name: '搜索节点' }).click();
    await expect(page.getByRole('searchbox', { name: '搜索节点' })).toBeVisible();
  });

  test('Timeout filtering is immediate, reversible and local to the subscription', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true, gridFixture: 'group' });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    const more = page.getByRole('button', { name: '更多', exact: true });
    const hide = page.getByRole('menuitemcheckbox', { name: '隐藏超时节点' });
    const tiles = page.locator('[data-node-tile]');
    await expect(tiles).toHaveCount(12);
    await expect(page.locator('[data-slot="mobile-status-toast"]')).toHaveCount(0);
    await more.click();
    await expect(hide).not.toBeChecked();
    await hide.click();
    await expect(tiles).toHaveCount(11);
    await expect(page.getByText('超时', { exact: true })).toHaveCount(0);
    await page.reload();
    await page.getByRole('button', { name: '节点', exact: true }).click();
    await expect(tiles).toHaveCount(11);
    await expect(page.locator('[data-slot="mobile-status-toast"]')).toHaveCount(0);
    await more.click();
    await expect(hide).toBeChecked();
    await hide.click();
    await expect(tiles).toHaveCount(12);
    await expect(tiles.last()).toContainText('超时');
  });

  test('Node display preferences persist and affect grouped and flat layouts', async ({ page }) => {
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true, gridFixture: 'group' });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    const more = page.getByRole('button', { name: '更多', exact: true });
    const first = page.locator('[data-node-tile]').first();
    const choose = async (name: string, choice: string) => {
      await more.click();
      await page.getByRole('menuitem', { name }).click();
      await page.getByRole('button', { name: choice, exact: true }).click();
      await expect(page.getByRole('dialog')).toHaveCount(0);
    };
    await expect(page.locator('[data-slot="mobile-status-toast"]')).toHaveCount(0);
    await expect(first).toHaveCSS('height', '64px');
    await choose('节点布局', '单列');
    await expect(first).toHaveCSS('width', '342px');
    await choose('节点尺寸', '紧凑');
    await expect(first).toHaveCSS('height', '52px');
    await choose('节点图标样式', '国旗');
    await expect(first.locator('.fi')).toBeVisible();
    await choose('节点排序', '按名称');
    await expect(page.getByText('按名称排序')).toBeVisible();
    await openUiPolishFixture(page, 'shell-toast', { probeFixture: true, gridFixture: 'flat' });
    await page.getByRole('button', { name: '节点', exact: true }).click();
    await expect(first).toHaveCSS('width', '342px');
    await expect(first).toHaveCSS('height', '52px');
    await expect(first.locator('.fi')).toBeVisible();
    await choose('节点布局', '双列');
    await choose('节点尺寸', '宽松');
    await expect(first).toHaveCSS('height', '76px');
    await expect(first).toHaveCSS('width', '167px');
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

  for (const connected of [false, true]) {
    test(`Connections hides rate arrows and placeholders with no active connections (connected=${connected})`, async ({ page }) => {
      await openUiPolishFixture(page, 'connections', { connected, initialConnections: [] });
      await expect(page.getByText(connected ? '当前没有活动连接' : '当前未连接', { exact: true })).toBeVisible();
      const strip = page.locator('[data-live-dot]').locator('../..');
      await expect(strip).toContainText(/0\s*个活动连接/);
      await expect(strip.locator('[data-rate-pair]')).toHaveCount(0);
      await expect(strip).not.toContainText(/[—–-]/);
    });
  }

  test('ConnectionDogStage runs bidirectional round-trips while transferring across Yellow/Black/Cocoa (outbound -> visible wait -> return -> re-depart -> stop on idle/close, max 8 concurrent)', async ({ page }) => {
    await page.clock.install();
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
    await expect(page.locator('[data-rate-pair="strip"] [data-rate-icon]')).toHaveCount(2);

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

    // Advance the browser clock by the locked leg duration, not a fixed 1200 ms per segment.
    await advanceLeg(page, waitDog, 2);
    await expect(waitDog).toHaveAttribute('data-run-phase', 'waiting', { timeout: 4000 });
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
    // Measure SVG geometry, not the filter region included in WebKit's client rect.
    const waitDogBox = await waitDog.evaluate(actor => {
      const dog = actor as SVGGElement;
      const box = dog.getBBox();
      const matrix = dog.getScreenCTM()!;
      const xs = [box.x, box.x + box.width].flatMap(x =>
        [box.y, box.y + box.height].map(y => new DOMPoint(x, y).matrixTransform(matrix).x));
      return { x: Math.min(...xs), width: Math.max(...xs) - Math.min(...xs) };
    });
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
    await advanceLeg(page, waitDog, 2);
    await expect(waitDog).toHaveAttribute('data-trip-count', '2', { timeout: 4500 });
    await expect(waitDog).toHaveAttribute('data-run-phase', 'outbound');
    await expect(waitDog).toHaveAttribute('data-route-stations', 'proc:chrome|rule:直连|node:direct');
    await expect(waitDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');

    // Pause download on Trip 2 (bytes unchanged, rates 0) -> arrives at destination and WAITS visibly again
    await pushConnections([
      existingProxy,
      existingDirect,
      { ...waitingDirect, bytesDown: 8192, bytesUp: 4096, throughputDownBps: 0, throughputUpBps: 0 },
    ]);
    await advanceLeg(page, waitDog, 2);
    await expect(waitDog).toHaveAttribute('data-run-phase', 'waiting', { timeout: 4000 });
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
    await advanceLeg(page, waitDog, 2);
    await expect(waitDog).toHaveCount(0, { timeout: 4500 });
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
    await advanceLeg(page, cocoaDog, 2);
    await expect(cocoaDog).toHaveAttribute('data-run-phase', 'returning', { timeout: 3500 });
    await expect(cocoaDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '1');
    await pushConnections([
      ...baseList,
      { ...earlyDataProxy, bytesDown: 2048, bytesUp: 2048, throughputDownBps: 0, throughputUpBps: 1024 },
    ]);
    await expect(cocoaDog).toHaveAttribute('data-continue-transferring', 'true');
    await advanceLeg(page, cocoaDog, 2);
    await expect(cocoaDog).toHaveAttribute('data-trip-count', '2', { timeout: 4500 });
    await expect(cocoaDog).toHaveAttribute('data-run-phase', 'outbound');
    await expect(cocoaDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '0');

    // Connection ends mid-outbound on Trip 2 without Trip 2 return data -> finishes current outbound leg and leaves cleanly
    await pushConnections(baseList);
    await expect(cocoaDog).toHaveCount(0, { timeout: 4500 });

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

    // Wait for Black chained dog to reach destination and wait, then trigger return via throughputDownBps > 0 alone (bytesDown still 0)
    await advanceLeg(page, blackChainedDog, 3);
    await expect(blackChainedDog).toHaveAttribute('data-run-phase', 'waiting', { timeout: 5000 });
    await expect(blackChainedDog).toHaveAttribute('data-waiting-station', 'node:新加坡 静态出口');

    await pushConnections([
      ...baseList,
      ...burstFlows.map((flow) =>
        flow.flowId === 'burst-black-9'
          ? { ...flow, bytesDown: 0, throughputDownBps: 2048 }
          : flow,
      ),
    ]);
    await expect(blackChainedDog).toHaveAttribute('data-run-phase', 'returning');
    await expect(blackChainedDog.locator('[data-dog-meat]')).toHaveAttribute('opacity', '1');
    // Because throughputDownBps > 0 remains active, Black chained dog starts Trip 2 outbound along the exact same 4-col route
    await advanceLeg(page, blackChainedDog, 3);
    await expect(blackChainedDog).toHaveAttribute('data-trip-count', '2', { timeout: 5500 });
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
          ? { ...flow, bytesDown: 4096, throughputDownBps: 2048 }
          : flow,
      ),
    ]);
    await advanceLeg(page, blackChainedDog, 3);
    await expect(blackChainedDog).toHaveAttribute('data-run-phase', 'returning', { timeout: 5500 });
    await pushConnections([
      ...baseList,
      ...burstFlows.filter((flow) => flow.flowId !== 'burst-black-9'),
    ]);
    await expect(blackChainedDog).toHaveCount(0, { timeout: 5500 });

    // Tap-to-focus still works and toggles off cleanly on second tap
    const directStageCard = stage.locator('[data-stage-card="node"][data-stage-card-id="node:direct"]');
    await directStageCard.click();
    await expect(directStageCard).toHaveAttribute('data-active', 'true');
    await directStageCard.click();
    await expect(directStageCard).toHaveAttribute('data-active', 'false');
  });

  test('ConnectionAnimationSettingsView renders 2x2 grid with Crab in bottom-right, and Crab walks cup-less outbound and with teacup returning on real download data', async ({ page }) => {
    // 1. Settings page 2x2 layout: Yellow (TL), Black (TR), Cocoa (BL), Crab (BR), default Yellow
    await page.clock.install();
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
    await advanceLeg(page, crabActor, 2);
    await expect(crabActor).toHaveAttribute('data-run-phase', 'waiting', { timeout: 4000 });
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
    await advanceLeg(page, crabActor, 2);
    await expect(crabActor).toHaveAttribute('data-trip-count', '2', { timeout: 4500 });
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
      { ...crabFlow, bytesDown: 16_384, throughputDownBps: 4096, throughputUpBps: 0 },
    ]);
    await expect(crabActor).toHaveAttribute('data-return-ready', 'true');
    await expect(crabActor).toHaveAttribute('data-run-phase', 'outbound');
    await advanceLeg(page, crabActor, 2);
    await expect(crabActor).toHaveAttribute('data-run-phase', 'returning', { timeout: 4000 });
    await expect(crabActor).toHaveAttribute('data-crab-cup', 'true');

    // Transfer stops during Trip 2 returning -> finishes returning and departs cleanly without looping again
    await pushConnections([
      existingYt,
      existingIg,
      { ...crabFlow, bytesDown: 16_384, throughputDownBps: 0, throughputUpBps: 0 },
    ]);
    await advanceLeg(page, crabActor, 2);
    await expect(crabActor).toHaveCount(0, { timeout: 4500 });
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
    await advanceLeg(page, closedActor, 2);
    await expect(closedActor).toHaveAttribute('data-run-phase', 'waiting', { timeout: 4000 });
    await expect(closedActor).toHaveAttribute('opacity', '1.000');
    await expect(closedActor).toHaveAttribute('data-crab-cup', 'false');
    await pushConnections([existingYt, existingIg]);
    await expect(closedActor).toHaveCount(0, { timeout: 1000 });
    await expect(stage).toHaveAttribute('data-active-dog-count', '0');
  });

    // ClientUpdateView & bottom-nav tests from upstream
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
      ios: true,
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

    // 4. Subsequent auto-check from opening 发布记录 (after switching channel resets kernelCatalog) MUST NOT animate
    const channelTrigger = page.getByRole('button', { name: '更新渠道', exact: true });
    await channelTrigger.click();
    await page.getByRole('option', { name: '测试版', exact: true }).click();
    await expect(page.getByText('暂无', { exact: true })).toBeVisible();

    await page.evaluate(() => {
      (window as unknown as { __holdNextKernelCatalog: () => void }).__holdNextKernelCatalog();
    });
    const switchVersionTrigger = page.getByRole('button', { name: '发布记录', exact: true });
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
    //    so a subsequent 发布记录 auto-check STILL does not animate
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
      ios: true,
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

      // Both actors pause between segments. Compare one running frame before either stops.
      const sample = await page.waitForFunction((style) => {
        const read = (speed: string) => {
          const actor = document.querySelector<HTMLElement>(
            '[data-dog-actor][data-flow-id="speed-' + speed + '-' + style + '"]',
          );
          if (!actor || actor.dataset.runPhase !== 'outbound') return null;
          return { progress: Number(actor.dataset.legProgress), gait: Number(actor.dataset.gaitPhase) };
        };
        const slow = read('slow');
        const fast = read('fast');
        return slow && fast && slow.gait > 0 && fast.gait > 0 && fast.progress >= 0.15
          ? { slow, fast } : null;
      }, style, { timeout: 1800 });
      const frame = await sample.jsonValue();
      if (!frame) throw new Error('Missing outbound animation frame');
      const { slow, fast } = frame;
      const slowLockedSpeedAttr = await slowActor.getAttribute('data-speed-multiplier');
      const slowLockedSegAttr = await slowActor.getAttribute('data-segment-duration-ms');
      const fastLockedSpeedAttr = await fastActor.getAttribute('data-speed-multiplier');
      const fastLockedSegAttr = await fastActor.getAttribute('data-segment-duration-ms');
      const slowSpeed = Number(slowLockedSpeedAttr);
      const fastSpeed = Number(fastLockedSpeedAttr);
      const slowSegMs = Number(slowLockedSegAttr);
      const fastSegMs = Number(fastLockedSegAttr);
      const { progress: slowProg, gait: slowGait } = slow;
      const { progress: fastProg, gait: fastGait } = fast;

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
  async function bypassSaves(page: Page) {
    return page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls
      .filter((call) => call.command === 'mobile_save_app_bypass_config')
      .map((call) => call.args));
  }

  test('AppBypassView exposes a full-row choice with keyboard focus and one save per toggle', async ({ page, browserName }) => {
    await openUiPolishFixture(page, 'app-bypass', { tunEnabled: false });
    const choice = page.getByRole('checkbox', { name: 'Chrome（直连绕过）', exact: true });
    await expect(choice).toHaveAttribute('data-slot', 'choice');
    await expect(choice).not.toBeChecked();
    expect(await choice.evaluate(input => {
      if (!(input instanceof HTMLInputElement) || !input.parentElement) return false;
      const row = input.parentElement;
      return input.offsetWidth === row.clientWidth && input.offsetHeight === row.clientHeight;
    })).toBe(true);
    await choice.click({ position: { x: 6, y: 6 } });
    await expect(choice).toBeChecked();
    // macOS WebKit uses Option-Tab to include non-text controls in keyboard navigation.
    const modifier = browserName === 'webkit' && process.platform === 'darwin' ? 'Alt+' : '';
    await choice.press(modifier + 'Tab');
    await expect(page.getByRole('checkbox', { name: /Firefox/ })).toBeFocused();
    await page.keyboard.press(modifier + 'Shift+Tab');
    await expect(choice).toBeFocused();
    const mark = choice.locator('+ span');
    await expect(mark).toHaveCSS('outline-width', '2px');
    await expect(mark.locator('svg')).toHaveCount(1);
    await page.keyboard.press('Space');
    await expect(choice).not.toBeChecked();
    await expect(mark.locator('svg')).toHaveCount(0);
    expect(await bypassSaves(page)).toMatchObject([
      { mode: 'blacklist', packages: ['com.android.chrome'] },
      { mode: 'all', packages: [] },
    ]);
  });

  test('AppBypassView does not silently widen an invalid saved whitelist', async ({ page }) => {
    await openUiPolishFixture(page, 'app-bypass', { tunEnabled: false, appBypassMode: 'whitelist' });
    await expect(page.getByText('应用名单无效')).toBeVisible();
    expect(await bypassSaves(page)).toEqual([]);
    await page.getByRole('button', { name: '恢复默认' }).click();
    await expect(page.getByText('遵循当前分流策略')).toBeVisible();
    expect((await bypassSaves(page)).at(-1)).toMatchObject({ mode: 'all', packages: [] });
  });

  test('AppBypassView keeps selected system apps visible and explains mode changes on narrow screens', async ({ page }) => {
    await openUiPolishFixture(page, 'app-bypass', {
      tunEnabled: false,
      appBypassMode: 'blacklist',
      appBypassPackages: ['com.android.settings'],
    });
    await page.setViewportSize({ width: 320, height: 480 });
    await page.evaluate(() => document.documentElement.dataset.mobileTheme = 'dark');
    const system = page.getByRole('checkbox', { name: /系统设置/ });
    await expect(system).toBeChecked();
    await expect(page.getByText('1 个应用直连', { exact: true })).toBeVisible();
    await page.getByRole('radio', { name: '选中代理' }).click();
    await expect(system).toBeChecked();
    await expect(page.getByText('1 个应用按策略分流', { exact: true })).toBeVisible();
    await expect(page.getByText('连接 VPN 后生效', { exact: true }).first()).toBeVisible();
    const search = page.getByRole('searchbox', { name: '搜索应用' });
    await search.fill('MOZILLA');
    await expect(page.getByRole('checkbox', { name: /Firefox/ })).toBeVisible();
    await expect(system).toHaveCount(0);
    await search.fill('no-match');
    await expect(page.getByText('未找到匹配的应用')).toBeVisible();
    await page.getByRole('button', { name: '清除搜索' }).click();
    await system.scrollIntoViewIfNeeded();
    await expect(system).toBeInViewport({ ratio: 0.99 });
    await expect(system).toBeChecked();
    // Removing the last selected system app also removes its row from this filter.
    await system.click();
    await expect(page.getByText('遵循当前分流策略')).toBeVisible();
    await expect(page.getByRole('radio', { name: '选中代理' })).toBeChecked();
    expect((await bypassSaves(page)).at(-1)).toMatchObject({ mode: 'all', packages: [], applyIfRunning: false });
    await expect(system).toHaveCount(0);
  });

  test('AppBypassView shows apps immediately, filters and applies selected rows to running TUN', async ({ page }) => {
    await openUiPolishFixture(page, 'app-bypass', { tunEnabled: true });

    await expect(page.getByText('该功能暂未开放，当前选项仅保存在本机。')).toHaveCount(0);
    await expect(page.getByText('分应用代理暂未开放')).toHaveCount(0);
    await expect(page.getByRole('radio', { name: '黑名单' })).toHaveCount(0);
    await expect(page.getByRole('radio', { name: '白名单' })).toHaveCount(0);

    await expect(page.getByText('遵循当前分流策略')).toBeVisible();
    await expect(page.getByText('Firefox', { exact: true })).toBeVisible();
    await expect(page.getByRole('checkbox', { name: /Chrome/ })).not.toBeChecked();
    await expect(page.getByRole('radio', { name: '全部代理' })).toHaveCount(0);
    await expect(page.getByRole('radio', { name: '选中直连' })).toBeChecked();
    await page.getByRole('radio', { name: '选中代理' }).click();
    await expect(page.getByText('遵循当前分流策略')).toBeVisible();
    await expect(page.getByRole('button', { name: '立即应用' })).toHaveCount(0);
    expect(await bypassSaves(page)).toEqual([]);
    await page.getByRole('radio', { name: '选中直连' }).click();
    await expect(page.getByText('Chrome', { exact: true })).toBeVisible();
    await expect(page.getByText('Firefox', { exact: true })).toBeVisible();
    await expect(page.getByText('系统设置', { exact: true })).toHaveCount(0);

    const filter = page.getByRole('button', { name: '筛选应用' });
    await filter.click();
    await page.getByRole('option', { name: '全部应用' }).click();
    await expect(page.getByText('系统设置', { exact: true })).toBeVisible();

    // Select Chrome -> saves blacklist with com.android.chrome and shows live apply bar
    const chromeRow = page.getByRole('checkbox', { name: /Chrome/ });
    await chromeRow.click({ position: { x: 24, y: 24 } });
    await expect(chromeRow).toBeChecked();
    await expect(page.getByText('1 个应用直连', { exact: true })).toBeVisible();

    const applyBtn = page.getByRole('button', { name: '立即应用' });
    await expect(applyBtn).toBeVisible();
    await applyBtn.click();

    // Verify IPC calls persisted blacklist & applied live to running TUN
    const callsAfterDirect = await page.evaluate(
      () => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls,
    );
    expect(
      callsAfterDirect.some(
        (c) =>
          c.command === 'mobile_save_app_bypass_config' &&
          c.args?.applyIfRunning === true && c.args.mode === 'blacklist' &&
          Array.isArray(c.args?.packages) &&
          (c.args.packages as string[]).includes('com.android.chrome'),
      ),
    ).toBe(true);
    await expect(applyBtn).toHaveCount(0);
    await expect(chromeRow).toBeChecked();
    expect(callsAfterDirect.filter(c => c.command === 'mobile_save_app_bypass_config' && c.args?.applyIfRunning)).toHaveLength(1);

    await filter.click();
    await page.getByRole('option', { name: '仅看已选' }).click();
    await expect(page.getByText('Firefox', { exact: true })).toHaveCount(0);
    await page.getByRole('button', { name: '清空已选' }).click();
    await expect(page.getByText('暂无已选应用')).toBeVisible();
    await expect(page.getByText('遵循当前分流策略')).toBeVisible();
    await applyBtn.click();
    await expect(applyBtn).toHaveCount(0);
    expect((await bypassSaves(page)).at(-1)).toMatchObject({ mode: 'all', packages: [], applyIfRunning: true });
    await filter.click();
    await page.getByRole('option', { name: '用户应用' }).click();
    await page.getByRole('radio', { name: '选中代理' }).click();
    await chromeRow.check();
    await applyBtn.click();
    await expect(applyBtn).toHaveCount(0);
    expect((await bypassSaves(page)).at(-1)).toMatchObject({
      mode: 'whitelist', packages: ['com.android.chrome'], applyIfRunning: true,
    });
    await chromeRow.uncheck();
    await expect(page.getByRole('radio', { name: '选中代理' })).toBeChecked();
    await applyBtn.click();
    await expect(applyBtn).toHaveCount(0);
    const saves = await bypassSaves(page);
    expect(saves.at(-1)).toMatchObject({ mode: 'all', packages: [], applyIfRunning: true });
    expect(saves.filter((args) => !(args?.packages as string[]).length).every((args) => args?.mode === 'all')).toBe(true);
  });

  test('Kubai progress toast keeps text DOM identity and pill/ring X-position rock-steady across rule ticks and morphs cleanly on completion', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await openUiPolishFixture(page, 'shell-toast');

    // Stage 1: fetching_config
    await page.evaluate(() => {
      (window as any).__mobileToastHarness.begin('sync-1', '正在加载配置文件…', null, 'fetching_config');
    });
    const toastRoot = page.locator('[data-slot="mobile-status-toast"]');
    const pill = page.locator('[data-kubai-toast-pill]');
    const ring = page.locator('[data-kubai-progress-ring]');
    const textEl = page.locator('[data-kubai-toast-text]');
    await expect(toastRoot).toBeVisible();
    await expect(textEl).toHaveText('正在加载配置文件…');

    // Under reduced motion, .m-kubai-text-swap MUST have animationName === 'none' (zero blink)
    const textAnim = await textEl.evaluate((el) => getComputedStyle(el).animationName);
    expect(textAnim).toBe('none');

    // Stage 2: loading_rules (1/43) -> mark text DOM node identity & baseline geometry
    await page.evaluate(() => {
      (window as any).__mobileToastHarness.update('sync-1', '正在加载规则 1/43', 20, 'loading_rules');
    });
    await expect(textEl).toHaveText('正在加载规则 1/43');
    const baseline = await page.evaluate(() => {
      const span = document.querySelector('[data-kubai-toast-text]') as HTMLElement | null;
      const p = document.querySelector('[data-kubai-toast-pill]') as HTMLElement | null;
      const r = document.querySelector('[data-kubai-progress-ring]') as HTMLElement | null;
      (window as any).__ruleTextNodeRef = span;
      return {
        messageSeq: (window as any).__mobileToastHarness.getToast()?.messageSeq ?? null,
        pillX: p?.getBoundingClientRect().x ?? 0,
        ringX: r?.getBoundingClientRect().x ?? 0,
      };
    });
    expect(baseline.messageSeq).toBe(2);

    // Ticks 7/43 -> 10/43 -> 43/43: SAME DOM node, SAME messageSeq, pill X & ring X delta <= 1px
    for (const [label, pct] of [
      ['正在加载规则 7/43', 36],
      ['正在加载规则 10/43', 44],
      ['正在加载规则 43/43', 88],
    ] as const) {
      await page.evaluate(
        ([msg, p]) => {
          (window as any).__mobileToastHarness.update('sync-1', msg, p, 'loading_rules');
        },
        [label, pct] as const,
      );
      await expect(textEl).toHaveText(label);
      const snap = await page.evaluate(() => {
        const span = document.querySelector('[data-kubai-toast-text]') as HTMLElement | null;
        const p = document.querySelector('[data-kubai-toast-pill]') as HTMLElement | null;
        const r = document.querySelector('[data-kubai-progress-ring]') as HTMLElement | null;
        return {
          sameNode: span === (window as any).__ruleTextNodeRef,
          messageSeq: (window as any).__mobileToastHarness.getToast()?.messageSeq ?? null,
          pillX: p?.getBoundingClientRect().x ?? 0,
          ringX: r?.getBoundingClientRect().x ?? 0,
        };
      });
      expect(snap.sameNode).toBe(true);
      expect(snap.messageSeq).toBe(baseline.messageSeq);
      expect(Math.abs(snap.pillX - baseline.pillX)).toBeLessThanOrEqual(1);
      expect(Math.abs(snap.ringX - baseline.ringX)).toBeLessThanOrEqual(1);
    }

    // Stage 3: applying_config -> advances messageSeq cleanly
    await page.evaluate(() => {
      (window as any).__mobileToastHarness.update('sync-1', '正在校验并保存配置…', 95, 'applying_config');
    });
    await expect(textEl).toHaveText('正在校验并保存配置…');
    const applyingSeq = await page.evaluate(
      () => (window as any).__mobileToastHarness.getToast()?.messageSeq ?? null,
    );
    expect(applyingSeq).toBe(baseline.messageSeq + 1);

    // Stage 4: completed -> in-place green checkmark badge + draw
    await page.evaluate(() => {
      (window as any).__mobileToastHarness.complete('sync-1', '配置添加成功');
    });
    await expect(toastRoot).toHaveAttribute('data-toast-state', 'completed');
    await expect(page.locator('[data-kubai-check-badge]')).toBeVisible();
    await expect(textEl).toHaveText('配置添加成功');
    await expect(ring).toHaveCount(0);
    await expect(pill).toBeVisible();
  });

  test('NodesView chevron opens GroupDetailView with inline probe progress and a single result toast', async ({ page }) => {
    const nextPoll = await controlProbePolls(page);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    // The parent probe marks its leaf nodes, not a separate job on each subgroup.
    await openUiPolishFixture(page, 'shell-toast', { connected: false, probeFixture: 'mixed-members' });

    // Switch to Nodes tab
    await page.getByRole('button', { name: '节点', exact: true }).click();
    await expect(page.getByRole('heading', { name: '节点', exact: true })).toBeVisible();

    // Group row right button opens group-detail (not a probe page)
    const detailBtn = page.getByRole('button', { name: '查看分组详情 节点选择' });
    await expect(detailBtn).toBeVisible();
    await detailBtn.click();

    const fixtureRoot = page.locator('[data-fixture-ready="true"]');
    await expect(fixtureRoot).toHaveAttribute('data-active-route', 'group-detail');

    const groupProbeBtn = page.locator('[data-group-probe-state]');
    const arc = groupProbeBtn.locator('circle[stroke-dashoffset]');
    const toastRoot = page.locator('[data-slot="mobile-status-toast"]');
    const toastText = page.locator('[data-kubai-toast-text]');
    await expect(toastRoot).toHaveCount(0);
    await expect(groupProbeBtn).toHaveAccessibleName('测速分组 节点选择');
    await expect(groupProbeBtn).toHaveText('测速');
    await groupProbeBtn.click();
    await expect(fixtureRoot).toHaveAttribute('data-active-route', 'group-detail');
    await expect(groupProbeBtn).toBeDisabled();
    await expect(groupProbeBtn).toHaveText('');
    await expect(arc).toBeVisible();
    await expect(arc).toHaveAttribute('stroke-dashoffset', '100');
    await expect(page.locator('[data-node-probing="true"]').first()).toBeVisible();
    expect(await toastRoot.count()).toBe(0);
    await nextPoll();
    await expect(groupProbeBtn).toHaveAccessibleName('节点选择 测速中，已完成 33%');
    expect(Number(await arc.getAttribute('stroke-dashoffset'))).toBeCloseTo(200 / 3);
    expect(await toastRoot.count()).toBe(0);
    await nextPoll();
    await expect(toastRoot).toHaveAttribute('data-toast-state', 'completed', { timeout: 10_000 });
    await expect(page.locator('[data-kubai-check-badge]')).toBeVisible();
    await expect(toastText).toHaveText('测速完成 · 3/3 可用');
    await expect(groupProbeBtn).toHaveAccessibleName('重新测速 节点选择');
    await expect(groupProbeBtn).toHaveText('重测');
    await expect(arc).toHaveCount(0);
    await expect(groupProbeBtn).toBeEnabled();
    await expect(page.locator('[data-node-probing="true"]')).toHaveCount(0);
    await expect(page.getByText('42ms').first()).toBeVisible();
    await expect(page.getByText('88ms').first()).toBeVisible();

    // A quick retest starts at zero and continues on the same group after Back.
    await groupProbeBtn.click();
    await expect(arc).toHaveAttribute('stroke-dashoffset', '100');
    await expect(toastRoot).toHaveCount(0);
    await page.getByRole('button', { name: '返回' }).click();
    await expect(fixtureRoot).toHaveAttribute('data-active-route', 'root');
    const rowProbe = page.getByRole('button', { name: /节点选择 测速中/ });
    await expect(rowProbe.locator('circle[stroke-dashoffset]')).toBeVisible();
    await nextPoll();
    await nextPoll();
    await expect(toastText).toHaveText('测速完成 · 3/3 可用');
    const calls = await page.evaluate(() => (window as unknown as { __uiPolishCalls: PolishFixtureCall[] }).__uiPolishCalls);
    expect(calls.filter(c => c.command === 'gui_probe_job_start')).toHaveLength(2);

    // A full probe replaces the previous group result with inline feedback.
    const nodesProbeBtn = page.locator('[data-tour-target="node-probe"]');
    await expect(nodesProbeBtn).toBeEnabled();
    await nodesProbeBtn.click();
    await expect(fixtureRoot).toHaveAttribute('data-active-route', 'root');
    await expect(toastRoot).toHaveCount(0);
    await expect(nodesProbeBtn.locator('circle[stroke-dashoffset]')).toBeVisible();
    await expect(nodesProbeBtn).toBeDisabled();
    await expect(nodesProbeBtn).toHaveAttribute('aria-busy', 'true');
    await nextPoll();
    await nextPoll();
    await expect(toastRoot).toHaveAttribute('data-toast-state', 'completed', { timeout: 10_000 });
    await expect(nodesProbeBtn).toBeEnabled();
  });

  test('ConnectionsView renders frameless rounded rate icons across tabs, keeps locked rate rails & full protocol/time on 360px, and fixes transparent AppTabs + sort hierarchy in dark mode', async ({ page }) => {
    const now = Date.now() - 10_000;
    const initialConnections = [
      {
        flowId: 'rate-nf-1',
        targetHost: 'ipv4-c001-sin001-ultra-long-edge-cache.1.oca.nflxvideo.net',
        targetPort: 8443,
        network: 'tcp',
        matchedRule: 'DOMAIN-SUFFIX,rr2---sn-npoe7n7z.googlevideo.com',
        outboundTag: '新加坡 03 | IPLC 高速流媒体全解锁专线优化节点 ×2',
        policyTag: '流媒体',
        processName: 'com.google.android.gms.persistent.sync.background',
        bytesDown: 38_400_000,
        bytesUp: 520_000,
        throughputDownBps: 128_400_000,
        throughputUpBps: 9_800_000,
        startedAtUnixMs: now,
        durationMs: 42_000,
      },
      {
        flowId: 'rate-yt-1',
        targetHost: 'rr2---sn-npoe7n7z.googlevideo.com',
        targetPort: 443,
        network: 'udp',
        matchedRule: '流媒体',
        outboundTag: '香港 01',
        policyTag: '流媒体',
        processName: 'YouTube',
        bytesDown: 24_800_000,
        bytesUp: 610_000,
        throughputDownBps: 0,
        throughputUpBps: 0,
        startedAtUnixMs: now - 2_000,
        durationMs: 65_000,
      },
    ];

    await openUiPolishFixture(page, 'connections', {
      connected: true,
      initialConnections,
    });

    // Switch to dark theme (both dataset and prefers-color-scheme: dark) and test narrow 360px viewport
    await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' });
    await page.setViewportSize({ width: 360, height: 800 });
    await page.evaluate(() => {
      document.documentElement.dataset.mobileTheme = 'dark';
    });
    await page.waitForTimeout(200);

    // 1. Top live status strip uses frameless strip rate pair with SVG icons & no overflow/collision even at 128 MB/s on 360px
    const stripPair = page.locator('[data-rate-pair="strip"]');
    await expect(stripPair).toBeVisible();
    await expect(stripPair.locator('svg[data-rate-icon="down"]')).toHaveCount(1);
    await expect(stripPair.locator('svg[data-rate-icon="up"]')).toHaveCount(1);
    await expect(stripPair).toContainText('128 MB/s');
    await expect(stripPair).toContainText('9.8 MB/s');

    const stripMetrics = await page.evaluate(() => {
      const strip = document.querySelector('[data-tour-target="connections"] > div') as HTMLElement | null;
      const leftGroup = strip?.firstElementChild as HTMLElement | null;
      const down = document.querySelector('[data-rate-pair="strip"] [data-rate-down]') as HTMLElement | null;
      const up = document.querySelector('[data-rate-pair="strip"] [data-rate-up]') as HTMLElement | null;
      const lRect = leftGroup?.getBoundingClientRect();
      const dRect = down?.getBoundingClientRect();
      const uRect = up?.getBoundingClientRect();
      return {
        overflow: strip ? strip.scrollWidth > strip.clientWidth + 1 : true,
        noCollision: Boolean(lRect && dRect && lRect.right < dRect.left),
        sameRow: Boolean(dRect && uRect && Math.abs(dRect.top - uRect.top) < 4 && uRect.left > dRect.right),
      };
    });
    expect(stripMetrics.overflow).toBe(false);
    expect(stripMetrics.noCollision).toBe(true);
    expect(stripMetrics.sameRow).toBe(true);

    // 2. Regression: transparent AppTabs active trigger uses --m-blue-text, flush underline, no white box;
    //    secondary sort bar uses --m-blue-text without duplicate underline; left alignment snaps cleanly to 24px rail
    const activeAppTab = page.getByRole('tab', { name: '按应用' });
    await expect(activeAppTab).toHaveAttribute('data-state', 'active');
    const chromeMetrics = await page.evaluate(() => {
      const tab = document.querySelector('[role="tab"][data-state="active"]') as HTMLElement;
      const tabCs = getComputedStyle(tab);
      const tabAfter = getComputedStyle(tab, '::after');
      const sortBtn = document.querySelector('[data-sort-active="true"]') as HTMLElement;
      const sortCs = getComputedStyle(sortBtn);
      const sortAfter = getComputedStyle(sortBtn, '::after');
      const dotLeft = document.querySelector('[data-live-dot]')?.getBoundingClientRect().left ?? -1;
      const headingLeft = document.querySelector('h2')?.getBoundingClientRect().left ?? -1;
      const sortLabelLeft = document.querySelector('[data-connection-sort-bar] > span')?.getBoundingClientRect().left ?? -1;
      const card = document.querySelector('[data-app-aggregate-card]') as HTMLElement;
      const cardInnerLeft = (card?.firstElementChild as HTMLElement | null)?.getBoundingClientRect().left ?? -1;
      return {
        tabBg: tabCs.backgroundColor,
        tabShadow: tabCs.boxShadow,
        tabColor: tabCs.color,
        tabAfterOpacity: tabAfter.opacity,
        tabAfterBottom: tabAfter.bottom,
        sortColor: sortCs.color,
        sortHasUnderline: sortAfter.content !== 'none',
        alignedLeft:
          Math.abs(dotLeft - 24) <= 1 &&
          Math.abs(headingLeft - 24) <= 1 &&
          Math.abs(sortLabelLeft - 24) <= 1 &&
          Math.abs(cardInnerLeft - 24) <= 1,
      };
    });
    expect(chromeMetrics.tabBg).toBe('rgba(0, 0, 0, 0)');
    expect(chromeMetrics.tabShadow).toMatch(/^(none|(?:rgba\(0, 0, 0, 0\) 0px 0px 0px 0px(?:, )?)+)$/);
    expect(chromeMetrics.tabColor).toBe('rgb(61, 155, 255)');
    expect(chromeMetrics.tabAfterOpacity).toBe('1');
    expect(chromeMetrics.tabAfterBottom).toBe('0px');
    expect(chromeMetrics.sortColor).toBe('rgb(61, 155, 255)');
    expect(chromeMetrics.sortHasUnderline).toBe(false);
    expect(chromeMetrics.alignedLeft).toBe(true);

    // 3. App aggregate cards lock rate rail across 128 MB/s vs 0 B/s & preserve full HH:MM:SS activity time on 360px
    const appCardsCheck = await page.evaluate(() => {
      const cards = Array.from(document.querySelectorAll('[data-app-aggregate-card]')) as HTMLElement[];
      const downLefts = cards.map((c) => c.querySelector('[data-rate-down]')?.getBoundingClientRect().left ?? -1);
      const upLefts = cards.map((c) => c.querySelector('[data-rate-up]')?.getBoundingClientRect().left ?? -1);
      const fullTimesVisible = cards.every((c) => {
        const timeEl = c.querySelector('[data-activity-time]') as HTMLElement | null;
        const rateEl = c.querySelector('[data-rate-pair]') as HTMLElement | null;
        if (!timeEl || !rateEl) return false;
        const tRect = timeEl.getBoundingClientRect();
        const rRect = rateEl.getBoundingClientRect();
        return /^\d{2}:\d{2}:\d{2}$/.test(timeEl.textContent?.trim() ?? '') && tRect.right <= rRect.left;
      });
      const anyOverflow = cards.some((c) => c.scrollWidth > c.clientWidth + 1);
      return {
        count: cards.length,
        railLocked:
          downLefts.length >= 2 &&
          Math.abs(downLefts[0] - downLefts[1]) < 0.5 &&
          Math.abs(upLefts[0] - upLefts[1]) < 0.5 &&
          Math.abs(downLefts[0] - upLefts[0]) < 0.5,
        fullTimesVisible,
        anyOverflow,
      };
    });
    expect(appCardsCheck.count).toBe(2);
    expect(appCardsCheck.railLocked).toBe(true);
    expect(appCardsCheck.fullTimesVisible).toBe(true);
    expect(appCardsCheck.anyOverflow).toBe(false);

    // 4. Switch to 按规则 -> locked stacked rate rail & long rule names truncate cleanly without clipping HH:MM:SS
    const ruleTab = page.getByRole('tab', { name: '按规则' });
    await ruleTab.click();
    await expect(ruleTab).toHaveAttribute('data-state', 'active');
    const ruleCheck = await page.evaluate(() => {
      const cards = Array.from(document.querySelectorAll('[data-rule-aggregate-card]')) as HTMLElement[];
      const downLefts = cards.map((c) => c.querySelector('[data-rate-down]')?.getBoundingClientRect().left ?? -1);
      const fullTimesVisible = cards.every((c) => {
        const timeEl = c.querySelector('[data-activity-time]') as HTMLElement | null;
        const rateEl = c.querySelector('[data-rate-pair]') as HTMLElement | null;
        if (!timeEl || !rateEl) return false;
        return timeEl.getBoundingClientRect().right <= rateEl.getBoundingClientRect().left;
      });
      const anyOverflow = cards.some((c) => c.scrollWidth > c.clientWidth + 1);
      return {
        count: cards.length,
        railLocked: downLefts.length >= 2 && Math.abs(downLefts[0] - downLefts[1]) < 0.5,
        fullTimesVisible,
        anyOverflow,
      };
    });
    expect(ruleCheck.count).toBe(2);
    expect(ruleCheck.railLocked).toBe(true);
    expect(ruleCheck.fullTimesVisible).toBe(true);
    expect(ruleCheck.anyOverflow).toBe(false);

    // 5. Switch to 按请求 -> even with 49-char package name on 360px, protocol & HH:MM:SS stay 100% visible, rate rail stays locked, zero overflow
    const reqTab = page.getByRole('tab', { name: '按请求' });
    await reqTab.click();
    const reqCheck = await page.evaluate(() => {
      const cards = Array.from(document.querySelectorAll('[data-connection-card]')) as HTMLElement[];
      const downLefts = cards.map((c) => c.querySelector('[data-rate-down]')?.getBoundingClientRect().left ?? -1);
      const upLefts = cards.map((c) => c.querySelector('[data-rate-up]')?.getBoundingClientRect().left ?? -1);
      const metaIntact = cards.every((c) => {
        const timeEl = c.querySelector('[data-activity-time]') as HTMLElement | null;
        const rateEl = c.querySelector('[data-rate-pair]') as HTMLElement | null;
        if (!timeEl || !rateEl) return false;
        const tRect = timeEl.getBoundingClientRect();
        const rRect = rateEl.getBoundingClientRect();
        const metaRow = timeEl.closest('span.whitespace-nowrap') as HTMLElement | null;
        return Boolean(
          metaRow &&
            /(TCP|UDP)/.test(metaRow.textContent ?? '') &&
            /^\d{2}:\d{2}:\d{2}$/.test(timeEl.textContent?.trim() ?? '') &&
            tRect.width > 30 &&
            tRect.right <= rRect.left,
        );
      });
      const anyOverflow = cards.some((c) => c.scrollWidth > c.clientWidth + 1);
      const docOverflow = document.documentElement.scrollWidth > document.documentElement.clientWidth + 1;
      return {
        count: cards.length,
        railAligned: downLefts.length >= 2 && Math.abs(downLefts[0] - downLefts[1]) < 0.5 && Math.abs(upLefts[0] - upLefts[1]) < 0.5,
        metaIntact,
        anyOverflow,
        docOverflow,
      };
    });
    expect(reqCheck.count).toBe(2);
    expect(reqCheck.railAligned).toBe(true);
    expect(reqCheck.metaIntact).toBe(true);
    expect(reqCheck.anyOverflow).toBe(false);
    expect(reqCheck.docOverflow).toBe(false);
  });

  test('QR scanner hides the video until a camera frame and releases an unready preview', async ({ page }) => {
    await page.clock.install();
    await page.addInitScript(() => {
      let releaseStream: ((stream: MediaStream) => void) | undefined;
      let track: MediaStreamTrack | undefined;
      let firstFrameReady = false;
      // Replace the navigator property so WebKit never opens the real camera.
      Object.defineProperty(navigator, 'mediaDevices', {
        configurable: true,
        value: {
          getUserMedia: () => {
            firstFrameReady = false;
            return new Promise<MediaStream>((resolve) => { releaseStream = resolve; });
          },
        },
      });
      HTMLVideoElement.prototype.play = function () {
        // A WebView can finish starting playback before reporting a usable frame.
        Object.defineProperties(this, {
          readyState: { get: () => firstFrameReady ? HTMLMediaElement.HAVE_CURRENT_DATA : HTMLMediaElement.HAVE_NOTHING },
          videoWidth: { get: () => firstFrameReady ? 320 : 0 },
          videoHeight: { get: () => firstFrameReady ? 240 : 0 },
        });
        return Promise.resolve();
      };
      Object.assign(window, {
        qrCameraFixture: {
          waitingForStream: () => Boolean(releaseStream),
          provideStream: () => {
            const canvas = document.createElement('canvas');
            const stream = canvas.captureStream(0);
            track = stream.getVideoTracks()[0];
            releaseStream?.(stream);
            releaseStream = undefined;
          },
          provideFrame: () => {
            firstFrameReady = true;
            document.querySelector('video')?.dispatchEvent(new Event('loadeddata'));
          },
          trackState: () => track?.readyState,
        },
      });
    });

    await openUiPolishFixture(page, 'add-sheet');
    const trigger = page.getByRole('button', { name: '扫码添加订阅', exact: true });
    const scanner = page.getByRole('dialog', { name: '扫码添加订阅' });
    const video = scanner.locator('video');
    const starting = scanner.getByText('正在打开摄像头…', { exact: true });
    const callCameraFixture = (action: 'waitingForStream' | 'provideStream' | 'provideFrame' | 'trackState') =>
      page.evaluate((method) => (window as unknown as {
        qrCameraFixture: Record<typeof method, () => boolean | string | undefined>;
      }).qrCameraFixture[method](), action);
    const provideStream = async () => {
      await expect.poll(() => callCameraFixture('waitingForStream')).toBe(true);
      await callCameraFixture('provideStream');
      await expect(video).toHaveCount(1);
      await expect(video).toHaveCSS('opacity', '0');
      await expect(video).toHaveAttribute('aria-hidden', 'true');
      await expect(starting).toBeVisible();
      await expect(scanner.getByRole('button', { name: '从相册识别二维码' })).toBeEnabled();
    };

    await trigger.click();
    await expect(starting).toBeVisible();
    await expect(video).toHaveCount(0);
    await provideStream();
    await callCameraFixture('provideFrame');
    await expect(scanner.getByText('将订阅或节点二维码置于框内')).toBeVisible();
    await expect(video).toHaveCSS('opacity', '1');
    await expect(video).toHaveCSS('pointer-events', 'none');
    await expect(video).not.toHaveAttribute('controls', '');
    await scanner.getByRole('button', { name: '取消', exact: true }).click();
    await expect(scanner).toBeHidden();
    expect(await callCameraFixture('trackState')).toBe('ended');

    await trigger.click();
    await provideStream();
    await page.clock.fastForward(8_100);
    await expect(scanner.getByText('摄像头预览不可用', { exact: true })).toBeVisible();
    await expect(video).toHaveCount(0);
    expect(await callCameraFixture('trackState')).toBe('ended');
    await expect(scanner.getByRole('button', { name: '重试开启摄像头' })).toBeEnabled();
    await expect(scanner.getByRole('button', { name: '从相册识别二维码' })).toBeEnabled();

    await scanner.getByRole('button', { name: '重试开启摄像头' }).click();
    await provideStream();
    await scanner.getByRole('button', { name: '取消', exact: true }).click();
    await expect(scanner).toBeHidden();
    expect(await callCameraFixture('trackState')).toBe('ended');
  });
});

test.describe('ClientUpdateView release notes card', () => {
  async function openReleaseNotes(
    page: Page,
    release: { version: string; notes: string | null; notesTruncated?: boolean },
    viewport = { width: 393, height: 851 },
  ) {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await openUiPolishFixture(page, 'client-update', {
      appVersion: '0.0.0',
      clientReleases: [{ ...release, publishedAt: '2026-11-17T09:50:49Z' }],
    });
    await page.setViewportSize(viewport);
    await page.getByRole('button', { name: '检查更新', exact: true }).click();
    const card = page.locator('[data-slot="card"]', { hasText: '查看更新日志' });
    await expect(card).toBeVisible();
    await expect(card.getByText(`v${release.version}`, { exact: true })).toBeVisible();
    await expect(card.getByText('2026-11-17', { exact: true })).toBeVisible();
    return card;
  }

  async function auditNotes(page: Page) {
    return page.evaluate(() => {
      const notes = document.getElementById('client-release-notes');
      const scrollParents: string[] = [];
      if (notes) {
        for (const el of [notes, ...Array.from(notes.querySelectorAll('*'))] as HTMLElement[]) {
          const style = getComputedStyle(el);
          if (/(auto|scroll)/.test(style.overflowY) || el.scrollHeight > el.clientHeight + 1) {
            if (el.tagName !== 'CODE') scrollParents.push(el.tagName);
          }
        }
      }
      const text = notes?.innerText ?? '';
      return {
        text,
        scrollParents,
        horizontalOverflow: document.documentElement.scrollWidth > document.documentElement.clientWidth,
        images: document.querySelectorAll('#client-release-notes img, #client-release-notes script').length,
      };
    });
  }

  for (const { width, theme } of [
    { width: 360, theme: 'light' },
    { width: 393, theme: 'dark' },
  ]) {
    test(`long notes read as structure, preview whole blocks and expand in page (${theme}, ${width}px)`, async ({ page }) => {
      const card = await openReleaseNotes(page, { version: '0.0.1', notes: LONG_RELEASE_NOTES }, { width, height: 851 });
      await page.evaluate((t) => { document.documentElement.dataset.mobileTheme = t; }, theme);

      const preview = await auditNotes(page);
      expect(preview.text).not.toMatch(/(^|\n)#{1,6}\s/);
      expect(preview.text).not.toContain('ZNet Sink v0.0.1');
      expect(preview.text).toContain('ZNet Sink is a cross-platform desktop proxy client powered by Zero.');
      expect(preview.text.trim().endsWith('detailed control and diagnostics.')).toBe(true);
      expect(preview.scrollParents).toEqual([]);
      expect(preview.horizontalOverflow).toBe(false);

      const toggle = card.getByRole('button', { name: '展开全部说明' });
      await expect(toggle).toHaveAttribute('aria-expanded', 'false');
      await toggle.click();
      await expect(card.locator('#client-release-notes')).toHaveAttribute('data-release-notes', 'expanded');
      await expect(card.getByRole('button', { name: '收起' })).toHaveAttribute('aria-expanded', 'true');

      const full = await auditNotes(page);
      expect(full.scrollParents).toEqual([]);
      expect(full.horizontalOverflow).toBe(false);
      expect(full.text).not.toMatch(/(^|\n)#{1,6}\s|\|---/);
      for (const heading of ['Capabilities', 'Everyday connections', 'Downloads and getting started', 'Installation acceptance waiver']) {
        await expect(card.getByRole('heading', { name: heading, exact: true })).toBeVisible();
      }
      await expect(card.getByText('Windows x86_64 · .exe (NSIS) or .msi', { exact: true })).toBeVisible();
      const last = card.getByText(/normal installation acceptance requirements\.$/);
      await last.scrollIntoViewIfNeeded();
      await expect(last).toBeInViewport({ ratio: 1 });

      // The external changelog link sits after the notes and stays reachable.
      const changelog = card.getByText('查看更新日志', { exact: true });
      await changelog.scrollIntoViewIfNeeded();
      await expect(changelog).toBeInViewport({ ratio: 1 });
      const lastBox = (await last.boundingBox())!;
      const linkBox = (await changelog.boundingBox())!;
      expect(linkBox.y).toBeGreaterThan(lastBox.y + lastBox.height);

      // Collapsing from deep in the page brings the card header back into view.
      await card.getByRole('button', { name: '收起' }).click();
      await expect(card.locator('#client-release-notes')).toHaveAttribute('data-release-notes', 'preview');
      await expect(card.getByText('v0.0.1', { exact: true })).toBeInViewport();
    });
  }

  test('short notes show fully without an expand control or the duplicate version heading', async ({ page }) => {
    const card = await openReleaseNotes(page, { version: '0.0.2-rc.202611170914', notes: SHORT_RELEASE_NOTES }, { width: 320, height: 700 });
    const audit = await auditNotes(page);
    expect(audit.text).not.toContain('0.0.2-rc.202611170914\n');
    expect(audit.text.startsWith('🐛 Bug Fixes')).toBe(true);
    await expect(card.getByRole('heading', { name: '🏠 Chores' })).toBeVisible();
    await expect(card.getByRole('listitem')).toHaveCount(3);
    await expect(card.getByRole('button', { name: '展开全部说明' })).toHaveCount(0);
    expect(audit.scrollParents).toEqual([]);
    expect(audit.horizontalOverflow).toBe(false);
  });

  test('empty notes keep the version row and say there is no description', async ({ page }) => {
    const card = await openReleaseNotes(page, { version: '0.0.3', notes: '   \n' });
    await expect(card.getByText('此版本未提供说明', { exact: true })).toBeVisible();
    await expect(page.locator('#client-release-notes')).toHaveCount(0);
    await expect(card.getByRole('button', { name: '展开全部说明' })).toHaveCount(0);
  });

  test('truncated notes point to the full changelog once fully expanded', async ({ page }) => {
    const card = await openReleaseNotes(page, { version: '0.0.1', notes: LONG_RELEASE_NOTES, notesTruncated: true });
    const notice = card.getByText('说明过长，此处只显示前一部分，完整内容请查看更新日志。', { exact: true });
    await expect(notice).toHaveCount(0);
    await card.getByRole('button', { name: '展开全部说明' }).click();
    await expect(notice).toBeVisible();
  });

  test('remote HTML, scripts and images in notes render as inert text', async ({ page }) => {
    const remoteRequests: string[] = [];
    page.on('request', (request) => {
      if (request.url().includes('release-notes-image.invalid')) remoteRequests.push(request.url());
    });
    const dialogs: string[] = [];
    page.on('dialog', (dialog) => { dialogs.push(dialog.type()); void dialog.dismiss(); });
    const card = await openReleaseNotes(page, { version: '0.0.9', notes: UNSAFE_RELEASE_NOTES }, { width: 360, height: 800 });
    const audit = await auditNotes(page);
    expect(audit.images).toBe(0);
    expect(audit.text).not.toMatch(/<img|<script|onerror|onclick|javascript:/);
    await expect(card.locator('#client-release-notes strong')).toHaveText('bold');
    await expect(card.locator('#client-release-notes code')).toHaveText('inline <code>');
    await expect(card.locator('#client-release-notes a')).toHaveCount(0);
    await card.getByText('a link.', { exact: false }).click();
    expect(await page.evaluate(() => (window as unknown as { __releaseNotesXss?: number }).__releaseNotesXss)).toBeUndefined();
    expect(remoteRequests).toEqual([]);
    expect(dialogs).toEqual([]);
  });
});
