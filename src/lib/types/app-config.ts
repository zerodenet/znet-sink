// Mirror of Rust models::app_config (v2 singleton AppConfig)

import type { DnsConfig } from './dns';
import type { RouteRuleRow, UserRuleSet } from './domain';
import type { ClientHostsConfig } from './hosts';
import type { ReleasePreferences } from './mobile-release';

export interface AppConfig {
  schemaVersion: number;
  activeProxyConfigId: string | null;
  selectionGeneration?: number;
  pendingProxyConfigActivation?: { targetId: string; targetRevision: number; startedAtUnixMs: number } | null;
  ui: AppUiConfig;
  startup: AppStartupConfig;
  core: AppCoreConfig;
  logs: AppLogConfig;
  update: ReleasePreferences;
  systemProxy: AppSystemProxyConfig;
  dns: DnsConfig;
  dnsDisabled?: boolean;
  /** Whether the user has explicitly customized client local DNS (P1 > profile P2). */
  dnsCustomized?: boolean;
  hosts?: ClientHostsConfig;
  userEndpoints: unknown[];
  userRuleSets?: UserRuleSet[];
  userRouteRules?: RouteRuleRow[];
}

export interface AppUiPageConfig {
  widgets: string[];
}

export interface AppUiConfig {
  theme: string;        // "light" | "dark" | "system"
  uiMode: string;       // "lite" | "pro"
  language: string;
  sidebarCollapsed: boolean;
  hiddenMenuKeys: string[];
  /** Unset follows endpoint declarations in the active profile. */
  endpointsMenuVisible?: boolean | null;
  trafficBallEnabled: boolean;
  trayRateEnabled: boolean;
  defaultRoute?: string | null;
  /** Optional per-page layout overrides for editable desktop pages (`overview`, `debug`). */
  pages?: Record<string, AppUiPageConfig>;
}

export interface AppStartupConfig {
  autoStart: boolean;
  autoConnect: boolean;
  mobileNotificationsEnabled: boolean;
}

export interface AppCoreConfig {
  kernel: string;
  executablePath?: string | null;
  downloadUrl?: string | null;
  workingDir?: string | null;
  socket?: string | null;
  networkProbeUrls: string[];
  urlTest: AppUrlTestConfig;
  udpUpstreamIdleTimeoutSeconds: number;
}

export interface AppUrlTestConfig {
  url: string;
  toleranceMs: number;
}

export interface AppLogConfig {
  level: string;
  maxEntries: number;
}

export interface AppSystemProxyConfig {
  localProxy: AppLocalProxyConfig;
  cleanupProxyOnExit: boolean;
  bypassRules: string[];
  tun: AppTunConfig;
}

export interface AppLocalProxyConfig {
  host: string;
  port: number;
}

export interface AppTunConfig {
  enabled: boolean;
  name?: string | null;
  tag: string;
  addr: string;
  secondaryAddr?: string | null;
  mtu: number;
  /** Destination CIDRs captured by automatic TUN routes. Empty means full capture. */
  includeCidrs: string[];
  dualStack: boolean;
  dnsHijack: boolean;
  sniff?: boolean;
  sniffOverrideDestination?: boolean;
  /** Android per-app VPN routing mode: "all" | "blacklist" | "whitelist". */
  appBypassMode: 'all' | 'blacklist' | 'whitelist';
  /** Android package names for per-app VPN routing. */
  appBypassPackages: string[];
}

export interface KernelSettingsExportResult {
  path: string;
  schemaVersion: string;
}

// ── Patch DTOs for partial updates ──

export interface AppConfigPatch {
  ui?: AppUiConfigPatch;
  startup?: AppStartupConfigPatch;
  core?: AppCoreConfigPatch;
  logs?: AppLogConfigPatch;
  update?: ReleasePreferences;
  systemProxy?: AppSystemProxyConfigPatch;
  dns?: DnsConfig;
  dnsDisabled?: boolean;
  dnsCustomized?: boolean;
  hosts?: ClientHostsConfig;
}

export interface AppUiConfigPatch {
  theme?: string;
  uiMode?: string;
  language?: string;
  sidebarCollapsed?: boolean;
  hiddenMenuKeys?: string[];
  endpointsMenuVisible?: boolean | null;
  trafficBallEnabled?: boolean;
  trayRateEnabled?: boolean;
  defaultRoute?: string | null;
  pages?: Record<string, AppUiPageConfig>;
}

export interface AppStartupConfigPatch {
  autoStart?: boolean;
  autoConnect?: boolean;
  mobileNotificationsEnabled?: boolean;
}

export interface AppCoreConfigPatch {
  executablePath?: string | null;
  downloadUrl?: string | null;
  workingDir?: string | null;
  socket?: string | null;
  networkProbeUrls?: string[];
  urlTest?: AppUrlTestConfigPatch;
  udpUpstreamIdleTimeoutSeconds?: number;
}

export interface AppUrlTestConfigPatch {
  url?: string;
  toleranceMs?: number;
}

export interface AppLogConfigPatch {
  level?: string;
  maxEntries?: number;
}

export interface AppSystemProxyConfigPatch {
  localProxy?: AppLocalProxyConfigPatch;
  cleanupProxyOnExit?: boolean;
  bypassRules?: string[];
  tun?: AppTunConfigPatch;
}

export interface AppLocalProxyConfigPatch {
  host?: string;
  port?: number;
}

export interface AppTunConfigPatch {
  enabled?: boolean;
  name?: string | null;
  tag?: string;
  addr?: string;
  secondaryAddr?: string | null;
  mtu?: number;
  includeCidrs?: string[];
  dualStack?: boolean;
  dnsHijack?: boolean;
  sniff?: boolean;
  sniffOverrideDestination?: boolean;
  appBypassMode?: 'all' | 'blacklist' | 'whitelist';
  appBypassPackages?: string[];
}
