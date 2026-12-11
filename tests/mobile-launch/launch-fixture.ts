import type { Page } from '@playwright/test';

type FixtureOptions = {
  theme?: string;
  holdConfig?: boolean;
  holdOptionalData?: boolean;
  onboarding?: boolean;
  native?: boolean;
};

declare global {
  interface Window {
    launchFixture: {
      calls: string[];
      mounts: number;
      releaseConfig: () => void;
      rejectConfig: () => void;
      releaseOptionalData: () => void;
    };
  }
}

export async function installLaunchFixture(page: Page, options: FixtureOptions = {}) {
  if (options.native !== false) {
    await page.addInitScript(() => {
      // Match the absolute native-UA detection without coupling assertions to
      // Chromium-specific mobile viewport emulation (also runs on WebKit).
      Object.defineProperty(navigator, 'userAgent', { get: () => 'Android ZNet Sink fixture' });
    });
  }

  await page.addInitScript((opts) => {
    if (opts.theme) localStorage.setItem('zero.mobile.theme', opts.theme);
    if (opts.onboarding === false) localStorage.setItem('zero_mobile_v2_onboarding_enabled', 'false');

    let holdConfig = Boolean(opts.holdConfig);
    let holdOptional = Boolean(opts.holdOptionalData);
    let nextId = 0;
    const configRequests: { resolve: () => void; reject: (reason: unknown) => void }[] = [];
    const optionalRequests: (() => void)[] = [];
    const fixture = window.launchFixture = {
      calls: [] as string[],
      mounts: 0,
      releaseConfig() {
        holdConfig = false;
        for (const request of configRequests.splice(0)) request.resolve();
      },
      rejectConfig() {
        holdConfig = false;
        for (const request of configRequests.splice(0)) {
          request.reject({ code: 'internal', message: 'Fixture: configuration unavailable' });
        }
      },
      releaseOptionalData() {
        holdOptional = false;
        for (const resolve of optionalRequests.splice(0)) resolve();
      },
    };
    const launchSelector = '[data-mobile-launch]';
    const seen = new WeakSet<Element>();
    new MutationObserver((entries) => {
      for (const { addedNodes } of entries) {
        for (const node of addedNodes) {
          if (!(node instanceof Element)) continue;
          const launch = node.matches(launchSelector) ? node : node.querySelector(launchSelector);
          if (launch && !seen.has(launch)) {
            seen.add(launch);
            fixture.mounts++;
          }
        }
      }
    }).observe(document, { childList: true, subtree: true });

    const disconnected = {
      connected: false,
      stage: 'disconnected',
      core_available: true,
      process: { state: 'not_started', kernel: 'zero' },
      stats: { upload_bps: 0, download_bps: 0, upload_total: 0, download_total: 0 },
      health: { healthy: false, outbound_devices: [] },
    };

    Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {
      metadata: { currentWindow: { label: 'main' } },
      transformCallback: () => ++nextId,
      invoke: async (command: string) => {
        fixture.calls.push(command);
        switch (command) {
          case 'app_config_get':
            if (holdConfig) await new Promise<void>((resolve, reject) => configRequests.push({ resolve, reject }));
            return { ui: {}, core: { urlTest: { url: 'http://example.invalid/check', toleranceMs: 50 } }, startup: {},
              systemProxy: { tun: { enabled: false, mtu: 1500, appBypassMode: 'all', appBypassPackages: [] },
                localProxy: { host: '127.0.0.1', port: 7890 }, bypassRules: [] } };
          case 'gui_dns_edit_snapshot':
            return { disabled: true, dnsHijack: false, digest: 'launch-fixture-dns', config: {
              servers: { system: { type: 'system' } }, default_server: 'system', dispatch: [], answer: { type: 'real' },
            } };
          case 'gui_interaction_surface_snapshot':
            return { navigation: [], actions: [], features: [] };
          case 'gui_mobile_platform_snapshot':
            // Usable UI, without a supported VPN in this fixture.
            return { platform: 'android', mobile: true, vpnSupported: false, vpnState: 'off', kernelState: 'idle' };
          case 'gui_connection_status':
            return disconnected;
          case 'mobile_get_effective_dns_snapshot':
            return { dns: { enabled: false, dnsHijack: true }, digest: null };
          case 'proxy_config_list':
          case 'subscription_list':
          case 'rule_set_list':
          case 'gui_proxy_nodes':
          case 'gui_config_proxy_nodes':
          case 'gui_config_policy_groups':
          case 'gui_policy_groups':
            return [];
          case 'gui_user_rule_sets_list':
            return { revision: '0', ruleSets: [] };
          case 'core_events_start':
            return { generation: 1 };
          case 'gui_connections':
            return { items: [], total: 0 };
          case 'logs_list':
          case 'logs_query':
            if (holdOptional) await new Promise<void>((resolve) => optionalRequests.push(resolve));
            return { items: [], hasMore: false };
          case 'get_mobile_system_integration_status':
            return {};
          case 'plugin:app|version':
            return '0.0.3-fixture';
          case 'plugin:event|listen':
            return ++nextId;
          default:
            return null;
        }
      },
    } });
    Object.defineProperty(window, '__TAURI_EVENT_PLUGIN_INTERNALS__', { value: { unregisterListener() {} } });
  }, options);
}
