// Mirror of Rust models::app_config

import type { DnsConfig } from './dns';

export interface ConfigOverrides { listener: boolean; dns: boolean; tun: boolean; urlTest: boolean; bypass: boolean; rules: boolean; }

export interface AppConfig {
  releasePreferences?: import('./mobile-release').ReleasePreferences;
  clientEdits?: Record<string, unknown> | null;
  resolved?: { key: keyof ConfigOverrides; label: string; source: string; value: string }[];
  overrides?: ConfigOverrides;
  schemaVersion: string;
  core: AppCoreConfig;
  logs: AppLogConfig;
  ui: AppUiConfig;
  localProxy: AppLocalProxyConfig;
  tun: AppTunConfig;
  dns: AppDnsConfig;
  routing: AppRoutingConfig;
  urlTest: AppUrlTestConfig;
  runtime: AppRuntimeConfig;
  bypass?: AppBypassConfig | null;
}

export interface AppCoreConfig {
  kernel: string;
  autoConnect: boolean;
  autoStart: boolean;
  cleanupProxyOnExit: boolean;
  executablePath?: string;
  downloadUrl?: string;
  configPath?: string;
  workingDir?: string;
  socket?: string;
  networkProbeUrls: string[];
}

export interface AppLogConfig {
  level: string;
  maxEntries: number;
}

export interface AppUiConfig {
  theme: string;        // "light" | "dark" | "system"
  uiMode: string;       // "lite" | "pro"
  sidebarCollapsed: boolean;
  hiddenMenuKeys: string[];
  /** Unset follows endpoint declarations in the active profile. */
  endpointsMenuVisible?: boolean | null;
  trafficBallEnabled: boolean;
  trayRateEnabled?: boolean;
  defaultRoute?: string;
}

export interface AppLocalProxyConfig {
  host: string;
  port: number;
  sourceProxyConfigId?: string;
  bypass: string[];
}

export interface AppTunConfig {
  /** Explicit local desired state. Undefined preserves legacy Lite auto-connect until first toggle. */
  enabled?: boolean;
  name?: string;
  addr: string;
  mask: string;
  secondaryAddr?: string;
  tag: string;
  mtu: number;
  /** Destination CIDRs captured by automatic TUN routes. Empty means full capture. */
  includeCidrs: string[];
  /** Destination CIDRs left on the host routing table instead of entering TUN. */
  excludeCidrs: string[];
  dualStack: boolean;
  dnsHijack: boolean;
  sniff?: boolean;
  sniffOverrideDestination?: boolean;
  /** Android per-app VPN routing mode: "all" | "blacklist" | "whitelist". */
  appBypassMode?: 'all' | 'blacklist' | 'whitelist';
  /** Android package names for per-app VPN routing. */
  appBypassPackages?: string[];
}

export interface AppDnsConfig {
  enabled: boolean;
  config?: DnsConfig;
  dnsHijack: boolean;
}

export interface AppRoutingConfig {
  injectCommonRules: boolean;
}

export interface AppUrlTestConfig {
  url: string;
  toleranceMs: number;
}

export interface AppRuntimeConfig {
  udpUpstreamIdleTimeoutSeconds: number;
}

export interface KernelSettingsExportResult {
  path: string;
  schemaVersion: string;
}

// Patch types for partial updates

export interface AppConfigPatch {
  overrides?: ConfigOverrides;
  core?: AppCoreConfigPatch;
  logs?: AppLogConfigPatch;
  ui?: AppUiConfigPatch;
  localProxy?: AppLocalProxyConfigPatch;
  tun?: AppTunConfigPatch;
  dns?: AppDnsConfigPatch;
  routing?: AppRoutingConfigPatch;
  urlTest?: AppUrlTestConfigPatch;
  runtime?: AppRuntimeConfigPatch;
  bypass?: AppBypassConfig;
}

export interface AppCoreConfigPatch {
  kernel?: string;
  autoConnect?: boolean;
  autoStart?: boolean;
  cleanupProxyOnExit?: boolean;
  executablePath?: string | null;
  downloadUrl?: string | null;
  configPath?: string | null;
  workingDir?: string | null;
  socket?: string | null;
  networkProbeUrls?: string[];
}

export interface AppLogConfigPatch {
  level?: string;
  maxEntries?: number;
}

export interface AppUiConfigPatch {
  theme?: string;
  uiMode?: string;
  sidebarCollapsed?: boolean;
  hiddenMenuKeys?: string[];
  endpointsMenuVisible?: boolean;
  trafficBallEnabled?: boolean;
  trayRateEnabled?: boolean;
  defaultRoute?: string | null;
}

export interface AppLocalProxyConfigPatch {
  host?: string;
  port?: number;
  sourceProxyConfigId?: string | null;
  bypass?: string[];
}

export interface AppTunConfigPatch {
  enabled?: boolean;
  name?: string | null;
  addr?: string;
  mask?: string;
  secondaryAddr?: string | null;
  tag?: string;
  mtu?: number;
  includeCidrs?: string[];
  excludeCidrs?: string[];
  dualStack?: boolean;
  dnsHijack?: boolean;
  sniff?: boolean;
  sniffOverrideDestination?: boolean;
  appBypassMode?: 'all' | 'blacklist' | 'whitelist';
  appBypassPackages?: string[];
}

export interface AppDnsConfigPatch {
  enabled?: boolean;
  config?: DnsConfig | null;
  dnsHijack?: boolean;
}

export interface AppRoutingConfigPatch {
  injectCommonRules?: boolean;
}

export interface AppUrlTestConfigPatch {
  url?: string;
  toleranceMs?: number;
}

export interface AppRuntimeConfigPatch {
  udpUpstreamIdleTimeoutSeconds?: number;
}

export interface AppBypassConfig {
  localNetworks: boolean;
  rules: string[];
}
