import { mobileAppConfig } from './mobile-app-config';
import { installBootstrapFixture } from '../mobile-launch/bootstrap-fixture';
import { expect, type Page } from '@playwright/test';

/** Mobile themes applied through `data-mobile-theme`, independent from the desktop `dark` class. */
export type MobileMenuTheme = 'light' | 'dark' | 'orange' | 'pink' | 'lavender' | 'mint' | 'peach';

export interface MobileMenusFixtureOptions {
  detailSubscriptionId?: string;
  coldStart?: boolean;
  theme?: MobileMenuTheme;
  /** Desktop `dark` class on `<html>`; deliberately allowed to disagree with the mobile theme. */
  desktopDark?: boolean;
  width?: number;
  height?: number;
  /** Hold local rule config reads until window.__releaseRuleReads() is called. */
  holdRuleReads?: boolean;
  /** Restrict held rule reads to one profile id (defaults to all proxy_config_get reads). */
  holdRuleReadsFor?: string;
  /** Make the active profile a subscription, as in the real device cold-start path. */
  activeProfileSubscription?: boolean;
  /** Mobile v2 page to push on top of the shell. */
  route?: string;
  routeParams?: Record<string, string>;
  sheet?: Record<string, unknown>;
  ruleSets?: Array<{ id: string; name: string; commonBinding?: { action: 'direct' | 'reject' } }>;
}

export const LONG_PROFILE_NAME = '机场订阅 · 香港 / 新加坡 / 日本 / 美国 多地区高速线路（每日更新）';

export const STATIC_EXIT_STORAGE_KEY = 'zero.mobile.staticExitDraft.v1';
export const STATIC_EXIT_SEED = {
  mode: 'chained',
  selectedProxyId: 'proxy-2',
  proxies: [
    { id: 'proxy-1', name: '示例落地 A', protocol: 'socks5', host: 'socks.example.net', port: '1080' },
    { id: 'proxy-2', name: '示例落地 B', protocol: 'http', host: 'exit.example.net', port: '8080' },
  ],
};

export async function seedStaticExitDraft(page: Page, draft = STATIC_EXIT_SEED) {
  await page.addInitScript(({ key, draft }) => {
    if (localStorage.getItem(key) === null) localStorage.setItem(key, JSON.stringify(draft));
  }, { key: STATIC_EXIT_STORAGE_KEY, draft });
}

/**
 * Opens the real Mobile v2 shell with an in-memory Tauri bridge. No kernel, VPN or system proxy
 * is started; only the commands the settings pages and sheets read are answered.
 */
export async function openMobileMenusFixture(page: Page, options: MobileMenusFixtureOptions = {}) {
  await installBootstrapFixture(page);
  const opts = { theme: 'light' as MobileMenuTheme, desktopDark: false, width: 390, height: 800, ...options };
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: opts.width, height: opts.height });
  await page.addInitScript(({ longName, theme, ruleSets, app, detailSubscriptionId, holdRuleReads, holdRuleReadsFor, activeProfileSubscription }) => {
    const routes = ruleSets.flatMap(({ id, commonBinding }) => commonBinding ? [{
      enabled: true, id, placement: 'before_profile',
      rule: { condition: { type: 'rule_set', tag: id }, action: { type: commonBinding.action } },
    }] : []);
    try {
      window.localStorage.setItem('zero_mobile_v2_onboarding_enabled', 'false');
      window.localStorage.setItem('zero.mobile.theme', theme);
    } catch {
      // Storage may be unavailable in restricted contexts.
    }
    const now = Date.now();
    const subscription = { url: 'https://example.test/sub', enabled: true, format: 'auto', updateIntervalSecs: 3600 };
    const managedSource = { pluginId: 'fixture', providerId: 'fixture', remoteSubscriptionId: 'managed', sealed: false };
    const profiles = [
      { id: 'prof-1', name: '日常订阅', format: 'zero', active: true, updatedAtUnixMs: now, createdAtUnixMs: now, content: { outbounds: [], route: { rules: routes.map(row => row.rule) } }, ...(activeProfileSubscription ? { subscription } : {}) },
      { id: 'prof-2', name: longName, format: 'zero', active: false, updatedAtUnixMs: now, createdAtUnixMs: now, content: { outbounds: [] } },
      { id: 'prof-3', name: '备用本地配置', format: 'zero', active: false, updatedAtUnixMs: now, createdAtUnixMs: now, content: { outbounds: [] } },
      { id: 'pending', name: '未同步订阅', content: null, subscription },
      ...(detailSubscriptionId ? [{ id: detailSubscriptionId, name: '测试', content: { outbounds: [] }, subscription }] : []),
      { id: 'managed', name: '无正文托管', content: null, managedSource },
      { id: 'paused', name: '停用订阅', content: null, subscription: { ...subscription, enabled: false } },
      { id: 'unknown', name: '待核对订阅', content: { outbounds: [] }, subscription: {
        ...subscription, pendingApply: { candidateRevision: 1, startedAtUnixMs: now },
      } },
    ].map(profile => ({ ...profile, revision: 2 }));
    window.addEventListener('fixture-replacement-unavailable', () => {
      profiles[1].content = null;
      profiles[1].revision++;
    });
    window.addEventListener('fixture-replacement-edited', () => { profiles[2].revision++; });
    let callbackId = 0;
    let releaseRuleReads: (() => void) | null = null;
    const ruleReadGate = holdRuleReads
      ? new Promise<void>((resolve) => { releaseRuleReads = resolve; })
      : null;
    const w = window as unknown as Record<string, unknown>;
    w.__releaseRuleReads = () => releaseRuleReads?.();
    w.__ruleReadCount = 0;
    w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
    w.__TAURI_INTERNALS__ = {
      transformCallback: () => ++callbackId,
      invoke: async function read(command: string, args?: Record<string, unknown>): Promise<unknown> {
        if (ruleReadGate && command === 'proxy_config_get' && (!holdRuleReadsFor || args?.id === holdRuleReadsFor)) {
          w.__ruleReadCount = (w.__ruleReadCount as number) + 1;
          await ruleReadGate;
        }
        switch (command) {
          case 'mobile_bootstrap_snapshot':
            return window.fixtureBootstrap(read);
          case 'plugin:app|version':
            return '0.0.3-dev.202612101010';
          case 'plugin:event|listen':
            return 1;
          case 'gui_mobile_platform_snapshot':
            return {
              platform: 'android', mobile: true, minimumAndroidApi: 24, runtimeOwner: 'android-vpn-service',
              bundledKernelAvailable: true, coreDistribution: 'bundled-with-application', adaptationState: 'adapted',
              vpnSupported: true, reason: null, kernelState: 'idle', vpnState: 'off', observationState: 'idle',
              coreInstanceId: null, profileId: null, configRevision: null, unsupportedCapabilities: [],
            };
          case 'gui_proxy_mode_status':
            return { currentMode: 'rule', requiresReconnect: false };
          case 'gui_connection_status':
            return {
              connected: false, state: 'disconnected', stage: 'disconnected', core_available: true,
              process: { state: 'not_started', kernel: 'zero' }, system_proxy: null, system_proxy_owned: false,
              health: { healthy: false, engine_version: '0.0.3', outbound_devices: [] },
              stats: { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 },
              active_proxy_config_id: 'prof-1', local_proxy_host: '127.0.0.1', local_proxy_port: 7890, last_error: null,
            };
          case 'gui_self_test_snapshot':
            return { activeProxyConfigId: 'prof-1', coreAvailable: true, blockingIssues: [] };
          case 'gui_connections':
            return { items: [], total: 0, limit: 80 };
          case 'logs_list':
            return { items: [], hasMore: false };
          case 'app_config_get':
            return structuredClone({ ...app, selectionGeneration: 0, userRouteRules: routes });
          case 'gui_user_rule_sets_list':
            return { revision: '1', ruleSets: ruleSets.map(({ id, name }) => ({ tag: id, name, source: { kind: 'local', rulesText: 'example.test' } })) };
          case 'builtin_rule_set_list':
            return [];
          case 'proxy_config_get':
            return profiles.find(profile => profile.id === args?.id);
          case 'proxy_config_list':
            return structuredClone(profiles);
          case 'gui_tun_status':
            return { enabled: false, managedByConfig: false };
          case 'proxy_config_remove': {
            const input = args?.input as { id: string; replacementId: string };
            window.dispatchEvent(new CustomEvent('fixture-remove', { detail: input }));
            const index = profiles.findIndex(profile => profile.id === input.id);
            if (index < 0) throw new Error('Missing deletion target');
            profiles.splice(index, 1);
            app.activeProxyConfigId = input.replacementId;
            return { removedId: input.id, wasActive: true, nextActiveId: input.replacementId, stoppedRuntime: false };
          }
          case 'gui_probe_settings_get':
            return { url: 'https://www.gstatic.com/generate_204', timeoutMs: 5000 };
          case 'gui_dns_edit_snapshot':
            return { config: app.dns, disabled: true, dnsHijack: true, digest: 'fixture-dns-digest' };
          case 'mobile_list_installed_apps':
            return [];
          case 'mobile_get_app_bypass_config':
            return { mode: 'all', packages: [] };
          case 'mobile_release_preferences':
            return {
              preferences: { clientAutoCheck: false, clientChannel: 'stable', kernelChannel: 'stable' },
              expectedRevision: '1', schedulerState: 'native-foreground', operation: null,
            };
          case 'mobile_release_catalog':
            return {
              source: args?.source ?? 'kernel', channel: args?.channel ?? 'stable', platform: 'android',
              checkedAtUnixMs: '1788697000000', catalogLimit: 30, requestId: 'req-menus', responseStatus: 200,
              reusedValidatedCache: false, targetStatus: 'android-kernel-plugin', targetReason: '', releases: [],
            };
          case 'subscriptions_list':
          case 'subscription_list':
          case 'plugins_list':
          case 'gui_list_rules':
          case 'gui_list_policy_groups':
          case 'gui_policy_groups':
          case 'gui_config_policy_groups':
          case 'gui_proxy_nodes':
            return [];
          default:
            return null;
        }
      },
    };
  }, { app: mobileAppConfig, longName: LONG_PROFILE_NAME, theme: opts.theme, ruleSets: opts.ruleSets ?? [], detailSubscriptionId: opts.detailSubscriptionId, holdRuleReads: opts.holdRuleReads ?? false, holdRuleReadsFor: opts.holdRuleReadsFor ?? null, activeProfileSubscription: opts.activeProfileSubscription ?? false });

  await page.goto('/mobile-v2-ui-polish.html?view=shell-toast' + (opts.coldStart ? '&cold-start' : ''));
  await expect(page.locator('[data-fixture-ready="true"]')).toBeVisible();
  await page.evaluate(({ theme, desktopDark }) => {
    document.documentElement.dataset.mobileTheme = theme;
    document.documentElement.classList.toggle('dark', desktopDark);
  }, opts);
  if (opts.route || opts.sheet) {
    await page.evaluate(({ route, routeParams, sheet }) => {
      const fixture = (window as unknown as {
        __mobileUiPolishFixture: {
          openPage: (page: string, params?: Record<string, string>) => void;
          openSheet: (sheet: Record<string, unknown>) => void;
        };
      }).__mobileUiPolishFixture;
      if (route) fixture.openPage(route, routeParams);
      if (sheet) fixture.openSheet(sheet);
    }, { route: opts.route, routeParams: opts.routeParams, sheet: opts.sheet });
  }
}
