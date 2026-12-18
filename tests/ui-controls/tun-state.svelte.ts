import type { AppConfig, AppTunConfigPatch } from '../../src/lib/types/app-config';

const mode = new URLSearchParams(window.location.search).get('mode');
export const guiState = $state({
  systemProxyRecoveryOpen: false,
  openSystemProxyRecovery() { guiState.systemProxyRecoveryOpen = true; },
  proxyMode: {currentMode: new URLSearchParams(location.search).get('route') === 'global' ? 'global' : 'rule', globalOutbound: 'node-a'},
  isSwitchingMode: false,
  isSelectingPolicy: false,
  setProxyMode: async (next: string, options?: {globalOutbound?: string}) => {
    guiState.isSwitchingMode = true;
    try {
      await new Promise(resolve => setTimeout(resolve, 200));
      if (new URLSearchParams(location.search).has('global-failure')) return {ok:false,message:'全局出口应用失败，保留原出口'};
      guiState.proxyMode = {currentMode:next,globalOutbound:options?.globalOutbound ?? guiState.proxyMode.globalOutbound};
      window.dispatchEvent(new CustomEvent('fixture-save',{detail:{mode:next,globalOutbound:options?.globalOutbound}}));
      return {ok:true};
    } finally { guiState.isSwitchingMode = false; }
  },
  blockingIssues: [] as string[],
  isTunEnabled: mode !== 'stopped',
  isSwitchingTun: false,
  tunStatus: { configSource: mode === 'profile' ? 'profile' : 'app', configSourceName: '测试配置' },
  refreshTunStatus: async () => {},
  refreshAll: async () => {},
  refreshNodeStateAfterConfigChange: async () => {},
  moduleDiagnostics: () => [
    {
      id: 'runtime-observation',
      title: '运行状态观测',
      state: 'ready' as const,
      summary: '规则模式 · 测试配置',
      facts: [
        { label: '代理模式', value: 'rule' },
        { label: '配置来源', value: '测试配置' },
      ],
    },
  ],
});
if (mode === 'profile-ping-only') {
  Object.assign(guiState, {
    connection: { coreAvailable: true, healthStatus: 'unknown', probeSource: 'ping_fallback' },
  });
}
window.addEventListener('fixture-mode-changed', event => {
  guiState.proxyMode = {...guiState.proxyMode,currentMode:(event as CustomEvent<string>).detail};
});
export const store = $state({ mobilePresentation: false, persistTheme: async (theme: string) => { store.selectedTheme = theme; }, interactionSurface: { actions: new Map(), navigation: new Map() }, isActionOperable: (_action: string) => true, selectedTheme: 'light', isSwitchingUiMode: false, switchUIMode: async (_mode: string) => {}, refreshInteractionSurface: async () => {}, isNavOperable: (_key: string) => true, isNavVisible: (key: string) => store.interactionSurface.navigation.get(key)?.visible ?? (store.uiMode === 'pro' || ['overview', 'nodes', 'profiles', 'logs', 'plugins', 'settings'].includes(key)), uiMode: (mode?.endsWith('-lite') ? 'lite' : 'pro') as 'lite' | 'pro', activeTab: 'settings', settingsSection: 'tun', preferredDnsScope: null as 'proxy' | 'client' | null, pendingEndpointEditTag: null as string | null, pendingRouteRulePrefill: null as { conditionKind: string; valuesText: string } | null, isInitialized: true, openTab: (tab: string) => { store.activeTab = tab; }, openSettings: (_section: string) => {}, openEndpointPolicyEditor: (tag: string) => { store.pendingEndpointEditTag = tag; store.activeTab = 'endpoints'; }, openRouteRulePrefill: (prefill: { conditionKind: string; valuesText: string }) => { store.pendingRouteRulePrefill = prefill; store.activeTab = 'rules'; } });
export type TunDnsHijackReadiness = {
  state: string; code?: string; message: string;
  features: { tunDualStack: { state: string }; tunDnsHijack: { state: string } };
};
export const inspectTunDnsHijackReadiness = async (): Promise<TunDnsHijackReadiness> => ({
  state: 'ready', message: 'ready',
  features: { tunDualStack: { state: 'supported' }, tunDnsHijack: { state: 'supported' } },
});
let config = {
  schemaVersion: 2,
  activeProxyConfigId: 'main',
  ui: { uiMode: 'pro', hiddenMenuKeys: [], trayRateEnabled: true },
  startup: { autoStart: false, autoConnect: false, mobileNotificationsEnabled: false },
  logs: { maxLogEntries: 1000, retentionDays: 7 },
  core: {
    kernel: 'zero',
    networkProbeUrls: [],
    urlTest: { url: 'http://www.gstatic.com/generate_204', toleranceMs: 50 },
    udpUpstreamIdleTimeoutSeconds: 30,
  },
  systemProxy: {
    localProxy: { host: '127.0.0.1', port: 7890 },
    cleanupProxyOnExit: true,
    bypassRules: ['16.0.0.0/8'],
    tun: {
      enabled: mode !== 'stopped',
      name: null,
      addr: '10.66.0.1/24',
      secondaryAddr: null,
      tag: 'tun',
      mtu: 1500,
      includeCidrs: [],
      dualStack: true,
      dnsHijack: false,
    },
  },
  dns: {
    servers: { system: { type: 'system' } },
    default_server: 'system',
    dispatch: [],
    answer: { type: 'real' },
  },
} as unknown as AppConfig;

export const getTunConfig = async () => structuredClone(config);
export async function applyFixtureTun(patch: AppTunConfigPatch): Promise<AppConfig> {
  // Keep the UI busy long enough to test duplicate-submit protection.
  await new Promise((resolve) => setTimeout(resolve, 400));
  if (mode === 'failure') throw { code: 'internal', message: '路由安装失败；已恢复旧 TUN 配置' };
  const currentTun = config.systemProxy.tun;
  config = {
    ...config,
    systemProxy: {
      ...config.systemProxy,
      tun: {
        ...currentTun,
        ...patch,
        name: patch.name === null ? undefined : patch.name ?? currentTun.name,
        secondaryAddr: patch.secondaryAddr === null ? undefined : patch.secondaryAddr ?? currentTun.secondaryAddr,
      },
    },
  };
  window.dispatchEvent(new CustomEvent('fixture-save', { detail: config.systemProxy.tun }));
  return structuredClone(config);
}

export const getGuiTunStatus = async () => ({ ...guiState.tunStatus, ipv4Egress:{availability:'available'},ipv6Egress:{availability:'unavailable'} });
