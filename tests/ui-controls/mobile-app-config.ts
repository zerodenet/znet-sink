import type { AppConfig } from '../../src/lib/types/app-config';

// Playwright serializes this seed separately into each page's IPC bridge.
export const mobileAppConfig: AppConfig = {
  schemaVersion: 2,
  activeProxyConfigId: 'prof-1',
  ui: { theme: 'system', uiMode: 'lite', language: 'zh', sidebarCollapsed: false,
    hiddenMenuKeys: [], trafficBallEnabled: false, trayRateEnabled: false },
  startup: { autoStart: false, autoConnect: false, mobileNotificationsEnabled: false },
  core: { kernel: 'zero', networkProbeUrls: [], udpUpstreamIdleTimeoutSeconds: 30,
    urlTest: { url: 'https://cp.cloudflare.com/generate_204', toleranceMs: 50 } },
  logs: { level: 'info', maxEntries: 1000 },
  update: { clientAutoCheck: false, clientChannel: 'stable', kernelChannel: 'stable' },
  systemProxy: {
    localProxy: { host: '127.0.0.1', port: 7890 }, cleanupProxyOnExit: true, bypassRules: [],
    tun: { enabled: false, tag: 'tun', addr: '10.66.0.1/24', mtu: 1500, includeCidrs: [],
      dualStack: true, dnsHijack: true, sniff: true, sniffOverrideDestination: true,
      appBypassMode: 'all', appBypassPackages: [] },
  },
  dnsDisabled: true,
  dns: { servers: { system: { type: 'system' } }, default_server: 'system', dispatch: [], answer: { type: 'real' } },
  userEndpoints: [], userRuleSets: [], userRouteRules: [],
};
