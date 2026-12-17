import { browser } from '$app/environment';
import { SvelteMap } from 'svelte/reactivity';
import { mainDownloadLabel, nodeIssueLabel, nodeWarningLabel, subscriptionDetail } from './subscription-detail';
import { mobileConnectFailureDetail, mobileConnectStatusDetail } from './connect-diagnostic';
import { listenConfigurationSources } from '$lib/services/configuration-catalog-events';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import bypassDefaults from '$lib/constants/bypass-defaults.json';
import { guiState } from '$lib/services/gui-state.svelte';
import { samePolicyScope, scopedPolicyGroups } from '$lib/features/policies/state.svelte';
import { overviewData } from '$lib/services/overview-data.svelte';
import {
  getAppConfig,
  getClientCoreSnapshot,
  getMobileBootstrapSnapshot,
  getAppErrorInfo,
  getDnsEditSnapshot,
  getGuiConnections,
  getGuiTrafficStats,
  getLogs,
  guiApplyDnsConfig,
  guiConnect,
  guiDisconnect,
  guiSelectPolicy,
  applyTunSettings,
  disableSystemProxy as disableSystemProxyCommand,
  enableSystemProxy as enableSystemProxyCommand,
  stopCoreProcess,
  updateAppConfig,
} from '$lib/services/core';
import {
  calibrateWebLaunchTrace,
  markWebLaunchStage,
} from '$lib/features/mobile-v2/launch-trace';
import { enableAndroidTun, disableAndroidTun } from '$lib/services/tun';
import {
  computeAppBypassFingerprint,
  formatAppBypassCaptureScope,
  formatAppBypassSubtitle,
  formatAppBypassSummary,
  readAppBypassSelection,
  listInstalledAndroidApps,
  normalizeAndroidPackages,
  saveMobileAppBypassConfig,
  type AppBypassChoice,
  type AppBypassMode,
  type InstalledAndroidApp,
} from '$lib/services/mobile-app-bypass';
import {
  getProfileSettings,
  isLocallyEdited,
  projectSettings,
  restoreProfileSettings,
  saveProfileSettings,
  type AppBypassConfig,
  type AppDnsConfig,
  type AppDnsConfigPatch,
  type ProfileSettings,
} from '$lib/features/mobile-v2/settings-snapshot';
import {
  addSubscriptionConfig, configWriteFailure, createProxyConfig, getProxyConfig, importProxyConfig,
  isBlockedByUnconfirmedRow, listProxyConfigs, listUserRuleSets, listBuiltinRuleSets, listenSubscriptionConfigProgress, setActiveProxyConfig,
  syncSubscriptionConfig, updateProxyConfig, type ApplyOutcome, type SubscriptionProgress, type ProfileOperationGuard,
} from '$lib/services/config';
import { recordSubscriptionError, subscriptionHistory, subscriptionUnconfirmed } from '$lib/services/subscription-outcome.svelte';
import { isUnknownConfigApply } from '$lib/services/apply-outcome';
import { cancelProbeJob, getProbeHistory, getProbeJob, startProbeJob } from 'virtual:znet-mobile-tools';
import type {
  FlowCloseOutcome,
  FlowCloseResult,
} from '$lib/features/flow-close/types';
import { profileRemovalGateway } from '$lib/features/profile-removal/client';
import { removalConfirmed } from '$lib/features/profile-removal/types';
import type {
  RemovalAction,
  RemovalGateway,
  RemovalPreview,
  RemovalResult,
} from '$lib/features/profile-removal/types';
import {
  getMobilePlatformSnapshot,
  getMobileSystemIntegrationStatus,
  openNativeAutoStartSettings,
  openNativeBatteryOptimizationSettings,
  openNativeOemBatterySettings,
  setNativeAutoStartEnabled,
  type MobilePlatformSnapshot,
} from '$lib/features/mobile/runtime';
import { mobileAboutGateway } from '$lib/services/mobile-about';
import {
  checkRuntimePermission,
  openAppSettings,
  requestRuntimePermission,
  type MobilePermissionStatus,
} from '$lib/services/mobile-permissions';
import {
  createRecommendedDnsConfig,
  getDnsAddressFamilyPolicy,
  projectDnsSettings,
  readDnsSettings,
  setDnsAddressFamilyPolicy,
  setDnsMode,
  validateDnsDraft,
} from '$lib/services/dns-config';
import type { AppConfig } from '$lib/types/app-config';
import type {
  DnsAddressFamilyPolicy,
  DnsConfig,
  DnsDraftIssue,
  DnsMode as KernelDnsMode,
  DnsServerConfig,
  DnsSettingsDraft,
  DnsSettingsInput,
} from '$lib/types/dns';
import type { ClientScope, GuiConnectionItem, ProbeJobSnapshot, ProxyMode } from '$lib/types/gui-api';
import type { ProxyConfig, ProxyDnsPreference, SubscriptionOptionsPatch } from '$lib/types/domain';
import type {
  MobileBypassAppItem,
  MobileConnectionItem,
  MobileLogItem,
  MobileNodeItem,
  MobilePolicyGroup,
  MobileProfileItem,
} from './demo-data';
import {
  countProjectedRulesByPolicy,
  createEmptyRulesProjection,
  projectActiveProfileRules,
  projectRuleSetMetadata,
  projectDemoRules,
  type ActiveProfileRulesProjection,
  type ProjectedRouteRule,
} from './rules-projection';
import { mobileNav } from './navigation.svelte';
import { trafficGateway } from '$lib/features/traffic/client';
import {
  classifyProbeFailure,
  computeGroupLastProbeAtMs,
  extractLatestProbeObservations,
  filterGroupMemberTags,
  filterVisibleNodes,
  formatRelativeTime,
  isNodeProbeTimedOut,
  sameProbeConfiguration,
  resolveMobilePolicyGroupProjection,
  isMobileRulesProjectionReady,
  type NodeProbeErrorKind,
  type RestoredProbeObservation,
} from './helpers';
import {
  deriveSampledConnectionRates,
  type ConnectionSortMode,
  type ConnectionThroughputSample,
  type ConnectionTrafficDirection,
} from './connections-stage';
import {
  extractOutboundTrafficTotals,
  normalizeTrafficNodeKey,
  type OutboundTrafficTotal,
  type TrafficStatsDimension,
  type TrafficStatsPeriod,
} from './traffic-stats';

const PREF_NODE_ICON_KEY = 'zero.mobile.nodeIconStyle';
const PREF_NODE_LAYOUT_KEY = 'zero.mobile.nodeLayout';
const PREF_NODE_SIZE_KEY = 'zero.mobile.nodeSize';
const PREF_CONNECTION_DOG_KEY = 'zero.mobile.connectionDogStyle';

const DEMO_BYPASS_PREF = 'zero.demo.appBypassSelection';
const PREF_DEMO_KEY = 'zero.mobile.demoMode';
const PREF_AUTO_HIDE_TIMEOUT_NODES_KEY = 'zero.mobile.autoHideTimeoutNodes';

export type DnsMode = KernelDnsMode | 'disabled';

export type NodeIconStyle = 'letter' | 'flag';
export type NodeLayout = 'list' | 'grid';
export type NodeSize = 'compact' | 'standard' | 'large';
export type ConnectionDogStyle = 'yellow' | 'black' | 'brown' | 'crab';
export type NodeSortBy = 'latency' | 'name' | 'protocol';
export type ConnProtocolFilter = 'all' | 'tcp' | 'udp' | 'dns';
export type ConnectionVisualState = 'disconnected' | 'connecting' | 'connected';

export type MobileToastTone = 'success' | 'info' | 'off' | 'error' | 'progress';
export type MobileToastIconTone = MobileToastTone | 'disconnect';

export type SubscriptionSyncStage =
  | 'fetching_config'
  | 'parsing_config'
  | 'loading_rules'
  | 'applying_config'
  | 'completed';

export interface SubscriptionSyncProgressPayload {
  subscriptionId: string;
  stage: SubscriptionSyncStage;
  completed?: number | null;
  total?: number | null;
  percent: number;
}

export interface MobileToastOptions {
  tone?: MobileToastTone;
  highlight?: string;
  durationMs?: number;
}

export interface MobileToast {
  id: number;
  message: string;
  highlight?: string;
  tone: MobileToastTone;
  persistentKey?: string;
  progressPercent?: number | null;
  progressStage?: SubscriptionSyncStage | string;
  justCompleted?: boolean;
  messageSeq?: number;
}

export type MobileProbeTerminalState =
  | 'completed'
  | 'partially_failed'
  | 'failed'
  | 'timed_out'
  | 'aborted'
  | 'invalidated';

export interface MobileProbeState {
  running: boolean;
  aborted: boolean;
  terminalState: MobileProbeTerminalState | null;
  groupName: string;
  scopeGroupName: string | null;
  done: number;
  total: number;
  activeJobId: number | null;
  pendingTags: string[];
  statusByTag: Record<string, 'waiting' | 'running' | 'done'>;
}

export type RemoteDnsValidationResult =
  | { ok: true; normalized: string; server: DnsServerConfig }
  | { ok: false; error: string };

export type OptionalDnsValidationResult =
  | { ok: true; empty: true; normalized: ''; server: undefined }
  | { ok: true; empty: false; normalized: string; server: DnsServerConfig }
  | { ok: false; error: string };

export interface ConnectionDogOption {
  id: ConnectionDogStyle;
  label: string;
}

export const CONNECTION_DOG_OPTIONS: readonly ConnectionDogOption[] = [
  { id: 'yellow', label: 'Yellow' },
  { id: 'black', label: 'Black' },
  { id: 'brown', label: 'Cocoa' },
  { id: 'crab', label: 'Crab' },
];

export function isConnectionDogStyle(value: unknown): value is ConnectionDogStyle {
  return value === 'yellow' || value === 'black' || value === 'brown' || value === 'crab';
}

export function getConnectionDogLabel(style: ConnectionDogStyle): string {
  switch (style) {
    case 'black':
      return 'Black';
    case 'brown':
      return 'Cocoa';
    case 'crab':
      return 'Crab';
    case 'yellow':
    default:
      return 'Yellow';
  }
}

export interface MobileDnsSnapshot {
  dnsHijack: boolean;
  mode: DnsMode;
  defaultServer: string;
  directServer: string;
  nodeServer: string;
  addressFamily: DnsAddressFamilyPolicy;
  fakeIpExcludeDomains: string[];
}

export interface MobileDnsDraftInput {
  mode: DnsMode;
  defaultServer: string;
  directServer: string;
  nodeServer: string;
  addressFamily: DnsAddressFamilyPolicy;
  fakeIpExcludeDomains: string | readonly string[];
}

export type MobileDnsDraftBuildResult =
  | {
      ok: true;
      draft: DnsSettingsDraft;
      issues: DnsDraftIssue[];
      projected: DnsSettingsInput & { enabled: boolean };
      patch: AppDnsConfigPatch;
    }
  | {
      ok: false;
      error: string;
      issues: DnsDraftIssue[];
    };

function isValidIpv4(host: string): boolean {
  const parts = host.split('.');
  if (parts.length !== 4) return false;
  return parts.every((part) => {
    if (!/^\d{1,3}$/.test(part)) return false;
    const num = Number(part);
    return Number.isInteger(num) && num >= 0 && num <= 255;
  });
}

function isValidIpv6(host: string): boolean {
  const unbracketed = host.startsWith('[') && host.endsWith(']') ? host.slice(1, -1) : host;
  if (!unbracketed.includes(':') || !/^[0-9a-fA-F:]+$/.test(unbracketed)) return false;
  try {
    const parsed = new URL(`http://[${unbracketed}]`);
    return Boolean(parsed.hostname);
  } catch {
    return false;
  }
}

function isValidDnsHostname(host: string): boolean {
  if (!host || host.length > 253) return false;
  if (isValidIpv4(host) || isValidIpv6(host)) return true;
  const labels = host.split('.');
  if (labels.length < 2) return false;
  const last = labels[labels.length - 1];
  if (/^\d+$/.test(last)) return false;
  return labels.every(
    (label) =>
      label.length >= 1 &&
      label.length <= 63 &&
      /^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/i.test(label),
  );
}

function parsePort(rawPort: string | undefined, fallback: number): number | null {
  if (!rawPort) return fallback;
  if (!/^\d{1,5}$/.test(rawPort)) return null;
  const port = Number(rawPort);
  return Number.isInteger(port) && port >= 1 && port <= 65535 ? port : null;
}

export function validateRemoteDnsInput(raw: string): RemoteDnsValidationResult {
  const trimmed = raw.trim();
  if (!trimmed) {
    return {
      ok: false,
      error: '请输入 DNS 地址（支持 IP、https://、tls://、quic:// 或 system）',
    };
  }
  if (/\s/.test(trimmed)) {
    return { ok: false, error: 'DNS 地址不能包含空格' };
  }
  if (trimmed.toLowerCase() === 'system') {
    return { ok: true, normalized: 'system', server: { type: 'system' } };
  }

  const schemeMatch = /^([a-z][a-z0-9+.-]*):\/\//i.exec(trimmed);
  if (schemeMatch) {
    const scheme = schemeMatch[1].toLowerCase();
    if (scheme !== 'https' && scheme !== 'tls' && scheme !== 'quic' && scheme !== 'udp') {
      return {
        ok: false,
        error: '仅支持 IP、https://（DoH）、tls://（DoT）、quic://（DoQ）、udp:// 或 system',
      };
    }
    let parsedUrl: URL;
    try {
      const rest = trimmed.slice(schemeMatch[0].length);
      parsedUrl = new URL(`https://${rest}`);
    } catch {
      return { ok: false, error: 'DNS 地址格式无效，请检查协议与主机名' };
    }
    const rawHost = parsedUrl.hostname;
    const host = rawHost.startsWith('[') && rawHost.endsWith(']') ? rawHost.slice(1, -1) : rawHost;
    if (!isValidDnsHostname(host)) {
      return { ok: false, error: 'DNS 服务器主机名或 IP 无效' };
    }
    const defaultPort = scheme === 'https' ? 443 : scheme === 'udp' ? 53 : 853;
    const port = parsePort(parsedUrl.port || undefined, defaultPort);
    if (port === null) {
      return { ok: false, error: 'DNS 端口必须在 1–65535 之间' };
    }

    if (scheme === 'https') {
      const path =
        parsedUrl.pathname && parsedUrl.pathname !== '/'
          ? `${parsedUrl.pathname}${parsedUrl.search}`
          : '/dns-query';
      const server: DnsServerConfig = { type: 'doh', host, port, path };
      return { ok: true, normalized: formatDnsServerToRemoteDns(server) ?? trimmed, server };
    }
    if (scheme === 'tls' || scheme === 'quic') {
      const server: DnsServerConfig = {
        type: scheme === 'tls' ? 'dot' : 'doq',
        host,
        port,
      };
      return { ok: true, normalized: formatDnsServerToRemoteDns(server) ?? trimmed, server };
    }
    const server: DnsServerConfig = { type: 'udp', host, port };
    return { ok: true, normalized: formatDnsServerToRemoteDns(server) ?? trimmed, server };
  }

  // Bracketed IPv6 with optional :port, e.g. [2606:4700:4700::1111]:53
  if (trimmed.startsWith('[')) {
    const match = /^\[([^\]]+)\](?::(\d+))?$/.exec(trimmed);
    if (!match || !isValidIpv6(match[1])) {
      return { ok: false, error: 'IPv6 DNS 地址格式无效' };
    }
    const port = parsePort(match[2], 53);
    if (port === null) return { ok: false, error: 'DNS 端口必须在 1–65535 之间' };
    const server: DnsServerConfig = { type: 'udp', host: match[1], port };
    return { ok: true, normalized: formatDnsServerToRemoteDns(server) ?? trimmed, server };
  }

  // Bare IPv6 address (multiple colons)
  if ((trimmed.match(/:/g)?.length ?? 0) >= 2) {
    if (!isValidIpv6(trimmed)) {
      return { ok: false, error: 'IPv6 DNS 地址格式无效' };
    }
    const server: DnsServerConfig = { type: 'udp', host: trimmed, port: 53 };
    return { ok: true, normalized: formatDnsServerToRemoteDns(server) ?? trimmed, server };
  }

  // Bare IPv4 with optional :port
  const ipv4Match = /^([^:]+)(?::([^:]+))?$/.exec(trimmed);
  if (ipv4Match && isValidIpv4(ipv4Match[1])) {
    const port = parsePort(ipv4Match[2], 53);
    if (port === null) return { ok: false, error: 'DNS 端口必须在 1–65535 之间' };
    const server: DnsServerConfig = { type: 'udp', host: ipv4Match[1], port };
    return { ok: true, normalized: formatDnsServerToRemoteDns(server) ?? trimmed, server };
  }

  return {
    ok: false,
    error: 'DNS 地址格式无效，请输入有效 IP（如 1.1.1.1）、DoH（https://...）、DoT（tls://...）、DoQ（quic://...）或 system',
  };
}

export function validateOptionalDnsInput(raw: string): OptionalDnsValidationResult {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { ok: true, empty: true, normalized: '', server: undefined };
  }
  const parsed = validateRemoteDnsInput(trimmed);
  if (!parsed.ok) return parsed;
  return { ok: true, empty: false, normalized: parsed.normalized, server: parsed.server };
}

export function formatDnsServerToRemoteDns(server: DnsServerConfig | undefined): string | null {
  if (!server) return null;
  if (server.type === 'system') return 'system';
  const rawHost = typeof server.host === 'string' ? server.host.trim() : '';
  if (!rawHost) return null;
  const hostPart = rawHost.includes(':') && !rawHost.startsWith('[') ? `[${rawHost}]` : rawHost;
  if (server.type === 'doh') {
    const portPart = server.port && server.port !== 443 ? `:${server.port}` : '';
    const path = server.path && server.path.startsWith('/') ? server.path : '/dns-query';
    return `https://${hostPart}${portPart}${path}`;
  }
  if (server.type === 'dot') {
    const portPart = server.port && server.port !== 853 ? `:${server.port}` : '';
    return `tls://${hostPart}${portPart}`;
  }
  if (server.type === 'doq') {
    const portPart = server.port && server.port !== 853 ? `:${server.port}` : '';
    return `quic://${hostPart}${portPart}`;
  }
  const portPart = server.port && server.port !== 53 ? `:${server.port}` : '';
  return `${hostPart}${portPart}`;
}

export function parseDnsExcludeDomains(input: string | readonly string[]): string[] {
  const items = Array.isArray(input) ? input : String(input).split(/[\r\n,，]+/);
  const seen = new Set<string>();
  const result: string[] = [];
  for (const raw of items) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(trimmed);
  }
  return result;
}

function compactDnsDisplay(address: string): string {
  const trimmed = address.trim();
  if (!trimmed) return '';
  if (trimmed.toLowerCase() === 'system') return 'system';
  const match = /^(?:https|tls|quic|udp):\/\/([^/?#]+)/i.exec(trimmed);
  return match ? match[1] : trimmed;
}

export function formatMobileDnsSummary(
  mode: DnsMode,
  remoteDns: string,
  directDns = '',
): { modeLabel: string; subtitle: string } {
  if (mode === 'disabled') {
    return {
      modeLabel: '已停用',
      subtitle: '跟随系统解析',
    };
  }
  const modeLabel = mode === 'fake_ip' ? 'Fake-IP' : '真实 IP';
  const remote = remoteDns.trim() || 'system';
  const direct = directDns.trim();
  if (direct) {
    return {
      modeLabel,
      subtitle: `远程 ${compactDnsDisplay(remote)} · 直连 ${compactDnsDisplay(direct)}`,
    };
  }
  return {
    modeLabel,
    subtitle: `远程 ${remote}`,
  };
}

export function readMobileDnsFromConfig(dns: AppDnsConfig | undefined): MobileDnsSnapshot {
  const draft = readDnsSettings(dns, dns?.dnsHijack ?? false);
  const servers = draft.dns.servers;
  const defaultKey = draft.dns.default_server;
  const directKey = draft.dns.policy?.direct_server;
  const nodeKey = draft.dns.policy?.node_server;

  const defaultServer =
    formatDnsServerToRemoteDns(servers[defaultKey]) ??
    formatDnsServerToRemoteDns(Object.values(servers)[0]) ??
    'system';
  const directServer = directKey ? (formatDnsServerToRemoteDns(servers[directKey]) ?? '') : '';
  const nodeServer = nodeKey ? (formatDnsServerToRemoteDns(servers[nodeKey]) ?? '') : '';
  const fakeIpAnswer = draft.dns.answer.type === 'fake_ip' ? draft.dns.answer : undefined;

  return {
    mode: dns?.enabled === false ? 'disabled' : draft.mode,
    dnsHijack: dns?.enabled !== false && draft.dnsHijack,
    defaultServer,
    directServer,
    nodeServer,
    addressFamily: getDnsAddressFamilyPolicy(draft.dns),
    fakeIpExcludeDomains: fakeIpAnswer ? [...fakeIpAnswer.exclude_domains] : [],
  };
}

export function createRecommendedMobileDnsDraft(
  mode: Exclude<DnsMode, 'disabled'> = 'fake_ip',
  existing?: AppDnsConfig,
): { baseConfig: AppDnsConfig; snapshot: MobileDnsSnapshot } {
  const config = createRecommendedDnsConfig(mode);
  const previous = readDnsSettings(existing, false).dns.answer;
  if (config.answer.type === 'fake_ip' && previous.type === 'fake_ip') {
    config.answer.cidr = previous.cidr;
    config.answer.ipv6_cidr = previous.ipv6_cidr;
  }
  const baseConfig: AppDnsConfig = {
    enabled: true,
    config,
    dnsHijack: existing?.enabled ? existing.dnsHijack : mode === 'fake_ip',
  };
  return {
    baseConfig,
    snapshot: readMobileDnsFromConfig(baseConfig),
  };
}

function dnsServersMatch(
  existing: DnsServerConfig | undefined,
  parsed: DnsServerConfig,
  normalized: string,
): boolean {
  if (!existing || existing.type !== parsed.type) return false;
  return formatDnsServerToRemoteDns(existing) === normalized;
}

function isKeyReferencedOutsideRole(
  dns: DnsConfig,
  key: string,
  role: 'default' | 'direct' | 'node',
): boolean {
  if (role !== 'default' && dns.default_server === key) return true;
  if (role !== 'direct' && dns.policy?.direct_server === key) return true;
  if (role !== 'node' && dns.policy?.node_server === key) return true;
  if (dns.dispatch.some((rule) => rule.server === key)) return true;
  if (dns.policy?.fallback_servers?.includes(key)) return true;
  if (dns.policy?.direct_fallback_servers?.includes(key)) return true;
  if (dns.policy?.node_fallback_servers?.includes(key)) return true;
  return false;
}

function allocateServerKey(dns: DnsConfig, preferred: string, fallbackPrefix: string): string {
  if (!Object.hasOwn(dns.servers, preferred)) return preferred;
  let index = 1;
  let candidate = fallbackPrefix;
  while (Object.hasOwn(dns.servers, candidate)) {
    candidate = `${fallbackPrefix}_${++index}`;
  }
  return candidate;
}

function mergeServerMetadata(
  prevServer: DnsServerConfig | undefined,
  parsedServer: DnsServerConfig,
  preserveDetour: boolean,
): DnsServerConfig {
  if (parsedServer.type === 'system') return { type: 'system' };
  const nextServer: DnsServerConfig = { ...parsedServer };
  if (prevServer && prevServer.type === parsedServer.type && prevServer.host === parsedServer.host) {
    if (prevServer.bootstrap?.length) nextServer.bootstrap = [...prevServer.bootstrap];
    if (prevServer.server_name) nextServer.server_name = prevServer.server_name;
    if (preserveDetour && prevServer.detour && nextServer.type !== 'doq') {
      nextServer.detour = prevServer.detour;
    }
  } else if (preserveDetour && prevServer?.detour && nextServer.type !== 'doq') {
    nextServer.detour = prevServer.detour;
  }
  return nextServer;
}

function ensureSystemServerKey(dns: DnsConfig): string {
  const existingEntry = Object.entries(dns.servers).find(([, server]) => server.type === 'system');
  if (existingEntry) return existingEntry[0];
  const key = allocateServerKey(dns, 'system', 'mobile_system');
  dns.servers[key] = { type: 'system' };
  return key;
}

function applyDefaultDnsServer(
  dns: DnsConfig,
  parsed: Extract<RemoteDnsValidationResult, { ok: true }>,
): void {
  const currentKey =
    dns.default_server && Object.hasOwn(dns.servers, dns.default_server)
      ? dns.default_server
      : 'remote';
  const prevServer = dns.servers[currentKey];
  if (dnsServersMatch(prevServer, parsed.server, parsed.normalized)) {
    return;
  }
  if (parsed.server.type === 'system') {
    const sysKey = ensureSystemServerKey(dns);
    dns.default_server = sysKey;
    if (dns.policy?.fallback_servers?.includes(sysKey)) {
      dns.policy.fallback_servers = dns.policy.fallback_servers.filter((name) => name !== sysKey);
    }
    return;
  }
  const canUpdateInPlace =
    prevServer?.type !== 'system' &&
    !isKeyReferencedOutsideRole(dns, currentKey, 'default');
  const targetKey = canUpdateInPlace
    ? currentKey
    : allocateServerKey(dns, 'remote', 'mobile_remote');
  dns.servers[targetKey] = mergeServerMetadata(
    canUpdateInPlace ? prevServer : undefined,
    parsed.server,
    true,
  );
  dns.default_server = targetKey;
  if (dns.policy?.fallback_servers?.includes(targetKey)) {
    dns.policy.fallback_servers = dns.policy.fallback_servers.filter((name) => name !== targetKey);
  }
}

function applyPolicyRoleServer(
  dns: DnsConfig,
  role: 'direct' | 'node',
  parsed: Extract<OptionalDnsValidationResult, { ok: true }>,
): void {
  const field = role === 'direct' ? 'direct_server' : 'node_server';
  const fallbackField = role === 'direct' ? 'direct_fallback_servers' : 'node_fallback_servers';

  if (parsed.empty) {
    if (dns.policy) {
      delete dns.policy[field];
      delete dns.policy[fallbackField];
    }
    return;
  }

  dns.policy ??= {};
  const existingKey = dns.policy[field];
  const existingServer = existingKey ? dns.servers[existingKey] : undefined;
  const existingDetourInvalid = role === 'node' && Boolean(existingServer?.detour);

  if (existingKey && !existingDetourInvalid && dnsServersMatch(existingServer, parsed.server, parsed.normalized)) {
    return;
  }

  if (parsed.server.type === 'system') {
    const sysKey = ensureSystemServerKey(dns);
    dns.policy[field] = sysKey;
    if (dns.policy[fallbackField]?.includes(sysKey)) {
      dns.policy[fallbackField] = dns.policy[fallbackField]?.filter((name) => name !== sysKey);
    }
    return;
  }

  const canUpdateInPlace =
    Boolean(existingKey && existingServer && existingServer.type !== 'system' && !existingDetourInvalid) &&
    !isKeyReferencedOutsideRole(dns, existingKey!, role);

  const preferredKey = role === 'direct' ? 'direct' : 'node';
  const targetKey = canUpdateInPlace
    ? existingKey!
    : allocateServerKey(dns, preferredKey, `mobile_${role}`);

  dns.servers[targetKey] = mergeServerMetadata(
    canUpdateInPlace ? existingServer : undefined,
    parsed.server,
    false,
  );
  dns.policy[field] = targetKey;
  if (dns.policy[fallbackField]?.includes(targetKey)) {
    dns.policy[fallbackField] = dns.policy[fallbackField]?.filter((name) => name !== targetKey);
  }
}

export function buildMobileDnsDraft(
  existing: AppDnsConfig | undefined,
  input: MobileDnsDraftInput,
): MobileDnsDraftBuildResult {
  const source: DnsSettingsInput = {
    config: existing?.config ?? createRecommendedDnsConfig('real'),
    dnsHijack: existing?.dnsHijack === true,
  };
  let draft = readDnsSettings(source, source.dnsHijack);

  const defaultValidation = validateRemoteDnsInput(input.defaultServer);
  const directValidation = validateOptionalDnsInput(input.directServer);
  const nodeValidation = validateOptionalDnsInput(input.nodeServer);

  if (input.mode === 'disabled') {
    return {
      ok: true, draft, issues: [],
      projected: { config: draft.dns, enabled: false, dnsHijack: false },
      patch: { enabled: false, dnsHijack: false },
    };
  }

  const fieldIssues: DnsDraftIssue[] = [];
  if (!defaultValidation.ok) {
    fieldIssues.push({ field: 'default_server', message: defaultValidation.error, severity: 'error' });
  }
  if (!directValidation.ok) {
    fieldIssues.push({ field: 'policy.direct_server', message: directValidation.error, severity: 'error' });
  }
  if (!nodeValidation.ok) {
    fieldIssues.push({ field: 'policy.node_server', message: nodeValidation.error, severity: 'error' });
  }
  if (fieldIssues.length > 0) {
    return {
      ok: false,
      error: fieldIssues.map((issue) => issue.message).join('；'),
      issues: fieldIssues,
    };
  }

  draft = setDnsMode(draft, input.mode);
  if (existing?.enabled) draft.dnsHijack = source.dnsHijack === true;
  draft.dns = setDnsAddressFamilyPolicy(draft.dns, input.addressFamily);

  if (defaultValidation.ok) applyDefaultDnsServer(draft.dns, defaultValidation);
  if (directValidation.ok) applyPolicyRoleServer(draft.dns, 'direct', directValidation);
  if (nodeValidation.ok) applyPolicyRoleServer(draft.dns, 'node', nodeValidation);

  if (input.mode === 'fake_ip' && draft.dns.answer.type === 'fake_ip') {
    draft.dns.answer.exclude_domains = parseDnsExcludeDomains(input.fakeIpExcludeDomains);
  }

  const issues = validateDnsDraft(draft);
  const errors = issues.filter((issue) => issue.severity === 'error');
  if (errors.length > 0) {
    return {
      ok: false,
      error: errors.map((issue) => issue.message).join('；'),
      issues,
    };
  }

  const projected = { ...projectDnsSettings(source, draft), enabled: true };
  return {
    ok: true,
    draft,
    issues,
    projected,
    patch: { enabled: true, config: projected.config, dnsHijack: projected.dnsHijack },
  };
}

function stableJsonValue(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map((item) => stableJsonValue(item));
  }
  if (value && typeof value === 'object') {
    const sorted: Record<string, unknown> = {};
    for (const key of Object.keys(value as Record<string, unknown>).sort()) {
      const next = (value as Record<string, unknown>)[key];
      if (next !== undefined) {
        sorted[key] = stableJsonValue(next);
      }
    }
    return sorted;
  }
  return value;
}

export function computeDnsSnapshotDigest(dns: AppDnsConfig | undefined): string {
  const normalized = {
    enabled: dns?.enabled === true,
    dnsHijack: dns?.dnsHijack === true,
    config: dns?.config ?? null,
  };
  return JSON.stringify(stableJsonValue(normalized));
}

export function readEffectiveTunDualStack(cfg: AppConfig | null | undefined): boolean {
  return Boolean(cfg?.systemProxy?.tun?.dualStack);
}

export function readEffectiveTunMtu(cfg: AppConfig | null | undefined): number {
  const raw = cfg?.systemProxy?.tun?.mtu;
  return typeof raw === 'number' && Number.isInteger(raw) && raw > 0 ? raw : DEFAULT_TUN_MTU;
}

export function readEffectiveTunSniff(cfg: AppConfig | null | undefined): boolean {
  if (typeof cfg?.systemProxy?.tun?.sniff === 'boolean') return cfg.systemProxy.tun.sniff;
  return true;
}

export function readEffectiveTunSniffOverrideDestination(cfg: AppConfig | null | undefined): boolean {
  if (typeof cfg?.systemProxy?.tun?.sniffOverrideDestination === 'boolean') {
    return cfg.systemProxy.tun.sniffOverrideDestination;
  }
  return true;
}

export function readTunBypassLanFromConfig(
  bypass: AppBypassConfig | null | undefined,
  defaults: readonly string[] = bypassDefaults,
): boolean {
  if (!bypass) return true;
  if (bypass.localNetworks) return true;
  if (defaults.length === 0) return false;
  const ruleSet = new Set(
    (bypass.rules ?? []).map((rule) => rule.trim().toLowerCase()).filter(Boolean),
  );
  return defaults.every((entry) => ruleSet.has(entry.trim().toLowerCase()));
}

export function mergeBypassLanRules(
  existing: AppBypassConfig | null | undefined,
  enabled: boolean,
  defaults: readonly string[] = bypassDefaults,
): AppBypassConfig {
  const defaultSet = new Set(defaults.map((entry) => entry.trim().toLowerCase()).filter(Boolean));
  const combinedExisting = [
    ...(existing?.localNetworks ? defaults : []),
    ...(existing?.rules ?? []),
  ];
  const seen = new Set<string>();
  const customRules: string[] = [];
  for (const raw of combinedExisting) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (defaultSet.has(key) || seen.has(key)) continue;
    seen.add(key);
    customRules.push(trimmed);
  }
  return {
    localNetworks: enabled,
    rules: enabled ? [...defaults, ...customRules] : customRules,
  };
}

export const DEFAULT_URL_TEST_URL = 'http://cp.cloudflare.com/generate_204';
export const DEFAULT_URL_TEST_TOLERANCE_MS = 50;
export const DEFAULT_LOCAL_PROXY_HOST = '127.0.0.1';
export const DEFAULT_LOCAL_PROXY_PORT = 7890;
export const DEFAULT_TUN_MTU = 1500;
export const MIN_TUN_MTU = 1280;
export const MAX_TUN_MTU = 9000;

export interface UrlTestPreset {
  label: string;
  url: string;
}

export const URL_TEST_PRESETS: readonly UrlTestPreset[] = [
  { label: 'Cloudflare', url: 'http://cp.cloudflare.com/generate_204' },
  { label: 'Google', url: 'http://www.gstatic.com/generate_204' },
  { label: 'Apple', url: 'http://captive.apple.com/hotspot-detect.html' },
];

export type UrlTestUrlValidationResult =
  | { ok: true; normalized: string }
  | { ok: false; error: string };

export type UrlTestToleranceValidationResult =
  | { ok: true; value: number }
  | { ok: false; error: string };

export type LocalProxyEndpointValidationResult =
  | { ok: true; host: string; port: number }
  | { ok: false; field: 'host' | 'port'; error: string };

export type TunMtuValidationResult =
  | { ok: true; value: number }
  | { ok: false; error: string };

export function validateUrlTestUrl(raw: string): UrlTestUrlValidationResult {
  const trimmed = raw.trim();
  const error = '测速地址必须使用完整的 http:// URL，不能包含账号密码或片段';
  if (!trimmed) {
    return { ok: false, error };
  }
  try {
    const normalizedUrl = new URL(trimmed);
    if (
      normalizedUrl.protocol !== 'http:' ||
      !normalizedUrl.hostname ||
      normalizedUrl.username ||
      normalizedUrl.password ||
      normalizedUrl.hash
    ) {
      return { ok: false, error };
    }
    return { ok: true, normalized: normalizedUrl.toString() };
  } catch {
    return { ok: false, error };
  }
}

export function validateUrlTestTolerance(raw: string | number): UrlTestToleranceValidationResult {
  const text = String(raw).trim();
  if (!text || !/^\d+$/.test(text)) {
    return { ok: false, error: '延迟容差必须是大于或等于 0 的整数毫秒值' };
  }
  const normalized = Number(text);
  if (!Number.isSafeInteger(normalized) || normalized < 0) {
    return { ok: false, error: '延迟容差必须是大于或等于 0 的整数毫秒值' };
  }
  return { ok: true, value: normalized };
}

export function formatUrlTestHostSubtitle(rawUrl: string): string {
  const trimmed = rawUrl.trim();
  if (!trimmed) return 'cp.cloudflare.com/generate_204';
  try {
    const parsed = new URL(trimmed);
    const host = parsed.host.replace(/^www\./i, '');
    const path = parsed.pathname === '/' ? '' : parsed.pathname;
    return `${host}${path}${parsed.search}`;
  } catch {
    return trimmed;
  }
}

const STRICT_IPV4_RE = /^(?:0|[1-9]\d{0,2})(?:\.(?:0|[1-9]\d{0,2})){3}$/;

function parseStrictIpv4Octets(host: string): [number, number, number, number] | null {
  if (!STRICT_IPV4_RE.test(host)) return null;
  const parts = host.split('.').map(Number);
  if (parts.length !== 4 || parts.some((part) => part > 255)) return null;
  return [parts[0], parts[1], parts[2], parts[3]];
}

function isStrictIpv4(host: string): boolean {
  return parseStrictIpv4Octets(host) !== null;
}

function parseStrictIpv6Hextets(host: string): number[] | null {
  if (!host.includes(':') || !/^[0-9a-fA-F:.]+$/.test(host)) return null;
  let candidate = host;
  if (candidate.includes('.')) {
    const lastColon = candidate.lastIndexOf(':');
    if (lastColon < 0) return null;
    const ipv4Tail = candidate.slice(lastColon + 1);
    const tailOctets = parseStrictIpv4Octets(ipv4Tail);
    if (!tailOctets) return null;
    const hi = ((tailOctets[0] << 8) | tailOctets[1]).toString(16);
    const lo = ((tailOctets[2] << 8) | tailOctets[3]).toString(16);
    candidate = `${candidate.slice(0, lastColon)}:${hi}:${lo}`;
  }
  const halves = candidate.split('::');
  if (halves.length > 2) return null;
  const isHextet = (part: string) => /^[0-9a-fA-F]{1,4}$/.test(part);
  if (halves.length === 1) {
    const groups = halves[0].split(':');
    if (groups.length !== 8 || !groups.every(isHextet)) return null;
    return groups.map((part) => parseInt(part, 16));
  }
  const left = halves[0] === '' ? [] : halves[0].split(':');
  const right = halves[1] === '' ? [] : halves[1].split(':');
  const missing = 8 - (left.length + right.length);
  if (missing < 1 || !left.every(isHextet) || !right.every(isHextet)) return null;
  return [
    ...left.map((part) => parseInt(part, 16)),
    ...Array<number>(missing).fill(0),
    ...right.map((part) => parseInt(part, 16)),
  ];
}

function isStrictIpv6(host: string): boolean {
  return parseStrictIpv6Hextets(host) !== null;
}

function isMulticastIpv4Octets(octets: readonly [number, number, number, number]): boolean {
  return octets[0] >= 224 && octets[0] <= 239;
}

function isMulticastIpv6Hextets(hextets: readonly number[]): boolean {
  if (hextets.length !== 8) return false;
  if ((hextets[0] & 0xff00) === 0xff00) return true;
  const isIpv4Mapped =
    hextets[0] === 0 &&
    hextets[1] === 0 &&
    hextets[2] === 0 &&
    hextets[3] === 0 &&
    hextets[4] === 0 &&
    hextets[5] === 0xffff;
  if (isIpv4Mapped) {
    const firstOctet = (hextets[6] >> 8) & 0xff;
    return firstOctet >= 224 && firstOctet <= 239;
  }
  return false;
}

function isMulticastIp(host: string): boolean {
  const ipv4 = parseStrictIpv4Octets(host);
  if (ipv4) return isMulticastIpv4Octets(ipv4);
  const ipv6 = parseStrictIpv6Hextets(host);
  if (ipv6) return isMulticastIpv6Hextets(ipv6);
  return false;
}

function unwrapLocalProxyHostCandidate(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed || /\s/.test(trimmed)) return null;
  if (trimmed.toLowerCase() === 'localhost') return 'localhost';
  if (trimmed.startsWith('[') || trimmed.endsWith(']')) {
    if (!trimmed.startsWith('[') || !trimmed.endsWith(']')) return null;
    const inner = trimmed.slice(1, -1);
    return isStrictIpv6(inner) ? inner : null;
  }
  if (isStrictIpv4(trimmed)) return trimmed;
  if (isStrictIpv6(trimmed)) return trimmed;
  return null;
}

function normalizeLocalProxyHost(raw: string): string | null {
  const candidate = unwrapLocalProxyHostCandidate(raw);
  if (!candidate) return null;
  if (candidate !== 'localhost' && isMulticastIp(candidate)) return null;
  return candidate;
}

export function isValidLocalProxyHost(raw: string): boolean {
  return normalizeLocalProxyHost(raw) !== null;
}

export function validateLocalProxyEndpoint(
  hostRaw: string,
  portRaw: string | number,
): LocalProxyEndpointValidationResult {
  const trimmedHost = hostRaw.trim();
  if (!trimmedHost) {
    return { ok: false, field: 'host', error: '监听地址不能为空' };
  }
  if (/\s/.test(trimmedHost)) {
    return { ok: false, field: 'host', error: '监听地址不能包含空格' };
  }
  const candidateHost = unwrapLocalProxyHostCandidate(trimmedHost);
  if (!candidateHost) {
    return { ok: false, field: 'host', error: '监听地址必须是有效的 IP 地址或 localhost' };
  }
  if (candidateHost !== 'localhost' && isMulticastIp(candidateHost)) {
    return { ok: false, field: 'host', error: '监听地址不能使用组播地址' };
  }
  const normalizedHost = candidateHost;
  const portText = String(portRaw).trim();
  if (!portText || !/^\d{1,5}$/.test(portText)) {
    return { ok: false, field: 'port', error: '监听端口必须在 1 到 65535 之间' };
  }
  const normalizedPort = Number(portText);
  if (!Number.isInteger(normalizedPort) || normalizedPort < 1 || normalizedPort > 65535) {
    return { ok: false, field: 'port', error: '监听端口必须在 1 到 65535 之间' };
  }
  return { ok: true, host: normalizedHost, port: normalizedPort };
}

export type LocalProxyPartialPatchResult =
  | { ok: true; patch: { host?: string; port?: number }; empty: boolean }
  | { ok: false; field: 'host' | 'port'; error: string };

export function buildLocalProxyPartialPatch(input: {
  host?: string;
  port?: number | string;
}): LocalProxyPartialPatchResult {
  const patch: { host?: string; port?: number } = {};
  if (input.host !== undefined) {
    const res = validateLocalProxyEndpoint(input.host, DEFAULT_LOCAL_PROXY_PORT);
    if (!res.ok) return res;
    patch.host = res.host;
  }
  if (input.port !== undefined) {
    const res = validateLocalProxyEndpoint(DEFAULT_LOCAL_PROXY_HOST, input.port);
    if (!res.ok) return res;
    patch.port = res.port;
  }
  return { ok: true, patch, empty: Object.keys(patch).length === 0 };
}

export type UrlTestPartialPatchResult =
  | { ok: true; patch: { url?: string; toleranceMs?: number }; empty: boolean }
  | { ok: false; field: 'url' | 'toleranceMs'; error: string };

export function buildUrlTestPartialPatch(input: {
  url?: string;
  toleranceMs?: number | string;
}): UrlTestPartialPatchResult {
  const patch: { url?: string; toleranceMs?: number } = {};
  if (input.url !== undefined) {
    const res = validateUrlTestUrl(input.url);
    if (!res.ok) return { ok: false, field: 'url', error: res.error };
    patch.url = res.normalized;
  }
  if (input.toleranceMs !== undefined) {
    const res = validateUrlTestTolerance(input.toleranceMs);
    if (!res.ok) return { ok: false, field: 'toleranceMs', error: res.error };
    patch.toleranceMs = res.value;
  }
  return { ok: true, patch, empty: Object.keys(patch).length === 0 };
}

export function formatLocalProxyEndpoint(host: string, port: number): string {
  const normalizedHost = host.trim();
  const formattedHost =
    normalizedHost.includes(':') && !normalizedHost.startsWith('[')
      ? `[${normalizedHost}]`
      : normalizedHost;
  return `${formattedHost}:${port}`;
}

export function formatMixedEndpointSummary(host: string, port: number): string {
  const normalizedHost = host.trim();
  if (!normalizedHost || normalizedHost === DEFAULT_LOCAL_PROXY_HOST) {
    return String(port);
  }
  return formatLocalProxyEndpoint(normalizedHost, port);
}

export function validateTunMtu(raw: string | number): TunMtuValidationResult {
  const text = String(raw).trim();
  if (!text || !/^\d+$/.test(text)) {
    return { ok: false, error: `MTU 必须在 ${MIN_TUN_MTU} 到 ${MAX_TUN_MTU} 之间` };
  }
  const value = Number(text);
  if (!Number.isInteger(value) || value < MIN_TUN_MTU || value > MAX_TUN_MTU) {
    return { ok: false, error: `MTU 必须在 ${MIN_TUN_MTU} 到 ${MAX_TUN_MTU} 之间` };
  }
  return { ok: true, value };
}

export function parseCustomBypassRules(input: string | readonly string[]): string[] {
  const items = Array.isArray(input) ? input : String(input).split(/\r?\n/);
  const seen = new Set<string>();
  const result: string[] = [];
  for (const raw of items) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(trimmed);
  }
  return result;
}

export function extractCustomBypassRules(
  bypass: AppBypassConfig | null | undefined,
  defaults: readonly string[] = bypassDefaults,
): string[] {
  if (!bypass) return [];
  const defaultSet = new Set(defaults.map((entry) => entry.trim().toLowerCase()).filter(Boolean));
  const seen = new Set<string>();
  const customRules: string[] = [];
  for (const raw of bypass.rules ?? []) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (defaultSet.has(key) || seen.has(key)) continue;
    seen.add(key);
    customRules.push(trimmed);
  }
  return customRules;
}

export function buildBypassConfigWithCustomRules(
  bypassLanEnabled: boolean,
  customRulesInput: string | readonly string[],
  defaults: readonly string[] = bypassDefaults,
): AppBypassConfig {
  const defaultSet = new Set(defaults.map((entry) => entry.trim().toLowerCase()).filter(Boolean));
  const customRules = parseCustomBypassRules(customRulesInput).filter(
    (entry) => !defaultSet.has(entry.toLowerCase()),
  );
  return {
    localNetworks: bypassLanEnabled,
    rules: bypassLanEnabled ? [...defaults, ...customRules] : customRules,
  };
}

export const OVERVIEW_MBPS_TO_BPS = 1_000_000;

export function overviewRateMbToBps(rateMbPerSec: number | undefined | null): number {
  if (typeof rateMbPerSec !== 'number' || !Number.isFinite(rateMbPerSec) || rateMbPerSec <= 0) {
    return 0;
  }
  return rateMbPerSec * OVERVIEW_MBPS_TO_BPS;
}

export function extractMobileSpeedSeries(
  history: ReadonlyArray<{ down: number; up: number }>,
  direction: 'down' | 'up',
  windowSize = 60,
): number[] {
  return history.slice(-windowSize).map((sample) => overviewRateMbToBps(sample[direction]));
}

export interface ImportSubscriptionOptions {
  existingSubscriptionId?: string;
  updateIntervalSecs?: number;
  userAgent?: string;
  useProxy?: boolean;
  websiteUrl?: string;
  probeAfterUpdate?: boolean;
  sendDeviceId?: boolean;
  preserveRules?: boolean;
  dnsPreference?: ProxyDnsPreference;
  fetchSiteIcon?: boolean;
}

export interface ImportLocalConfigOptions {
  preserveRules?: boolean;
  dnsPreference?: ProxyDnsPreference;
}

export interface UpdateSubscriptionOptionsInput {
  name?: string;
  url?: string;
  userAgent?: string;
  useProxy?: boolean;
  websiteUrl?: string;
  decryptPassword?: string;
  clearDecryptPassword?: boolean;
  probeAfterUpdate?: boolean;
  sendDeviceId?: boolean;
  preserveRules?: boolean;
  dnsPreference?: ProxyDnsPreference;
  fetchSiteIcon?: boolean;
}

export type ProfileWebsiteUrlValidationResult =
  | { ok: true; normalized?: string }
  | { ok: false; error: string };

export const MAX_WEBSITE_URL_LENGTH = 2048;

export function validateProfileWebsiteUrl(raw: string): ProfileWebsiteUrlValidationResult {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { ok: true, normalized: undefined };
  }
  if (trimmed.length > MAX_WEBSITE_URL_LENGTH) {
    return { ok: false, error: '官网地址长度不能超过 2048 个字符' };
  }
  if (!/^https?:\/\/\S+$/i.test(trimmed)) {
    return { ok: false, error: '官网地址必须以 http:// 或 https:// 开头' };
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return { ok: false, error: '官网地址必须以 http:// 或 https:// 开头' };
    }
    if (parsed.username || parsed.password) {
      return { ok: false, error: '官网地址不能包含用户名或密码' };
    }
    return { ok: true, normalized: trimmed };
  } catch {
    return { ok: false, error: '官网地址格式无效，请检查链接' };
  }
}

export type SubscriptionUrlValidationResult =
  | { ok: true; normalized: string }
  | { ok: false; error: string };

export function validateSubscriptionHttpUrl(rawUrl: string): SubscriptionUrlValidationResult {
  const trimmedUrl = rawUrl.trim();
  if (!trimmedUrl) {
    return { ok: false, error: '请输入有效的 HTTP/HTTPS 订阅链接' };
  }
  if (!/^https?:\/\/\S+$/i.test(trimmedUrl)) {
    return {
      ok: false,
      error: '订阅链接仅支持单行 http:// 或 https:// 地址，节点链接或配置请按本地配置导入',
    };
  }
  try {
    const parsed = new URL(trimmedUrl);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return { ok: false, error: '订阅链接仅支持 http:// 或 https:// 协议' };
    }
    if (!parsed.hostname) {
      return { ok: false, error: '订阅链接缺少有效域名，请检查地址' };
    }
    return { ok: true, normalized: trimmedUrl };
  } catch {
    return { ok: false, error: '订阅链接格式有误，请检查地址后重试' };
  }
}

export function buildSubscriptionImportPayload(
  url: string,
  name: string | undefined,
  options?: ImportSubscriptionOptions,
): {
  id?: string;
  name: string;
  url: string;
  enabled: true;
  updateIntervalSecs?: number;
  userAgent?: string;
  useProxy?: boolean;
  websiteUrl?: string;
  probeAfterUpdate?: boolean;
  sendDeviceId?: boolean;
  preserveRules?: boolean;
  dnsPreference?: ProxyDnsPreference;
  fetchSiteIcon?: boolean;
} {
  const cleanUrl = url.trim();
  const rawDisplayName =
    name?.trim() ||
    (() => {
      try {
        return new URL(cleanUrl).hostname.split('.')[0] || '新订阅';
      } catch {
        return '新订阅';
      }
    })();
  const displayNameChars = Array.from(rawDisplayName);
  const displayName =
    displayNameChars.length > 32 ? displayNameChars.slice(0, 32).join('') : rawDisplayName;
  const existingId = options?.existingSubscriptionId?.trim() || undefined;
  const interval =
    typeof options?.updateIntervalSecs === 'number' &&
    Number.isFinite(options.updateIntervalSecs) &&
    options.updateIntervalSecs > 0
      ? Math.round(options.updateIntervalSecs)
      : undefined;
  const userAgent = options?.userAgent?.trim() || undefined;
  const useProxy = typeof options?.useProxy === 'boolean' ? options.useProxy : undefined;
  const websiteUrl = options?.websiteUrl?.trim() || undefined;
  const probeAfterUpdate =
    typeof options?.probeAfterUpdate === 'boolean' ? options.probeAfterUpdate : undefined;
  const sendDeviceId =
    typeof options?.sendDeviceId === 'boolean' ? options.sendDeviceId : undefined;
  const preserveRules =
    typeof options?.preserveRules === 'boolean' ? options.preserveRules : undefined;
  const dnsPreference =
    options?.dnsPreference;
  const fetchSiteIcon =
    typeof options?.fetchSiteIcon === 'boolean' ? options.fetchSiteIcon : undefined;
  return {
    ...(existingId !== undefined ? { id: existingId } : {}),
    name: displayName,
    url: cleanUrl,
    enabled: true,
    ...(interval !== undefined ? { updateIntervalSecs: interval } : {}),
    ...(userAgent !== undefined ? { userAgent } : {}),
    ...(useProxy !== undefined ? { useProxy } : {}),
    ...(websiteUrl !== undefined ? { websiteUrl } : {}),
    ...(probeAfterUpdate !== undefined ? { probeAfterUpdate } : {}),
    ...(sendDeviceId !== undefined ? { sendDeviceId } : {}),
    ...(preserveRules !== undefined ? { preserveRules } : {}),
    ...(dnsPreference !== undefined ? { dnsPreference } : {}),
    ...(fetchSiteIcon !== undefined ? { fetchSiteIcon } : {}),
  };
}

export interface MobileFlowCloseResult {
  ok: boolean;
  message: string;
  closed: number;
  ended: number;
  failed: number;
  truncated?: boolean;
  inspectedCount?: number;
}

export interface MobileFlowCloseScope {
  ok: boolean;
  inventoryId: string | null;
  totalInspected: number;
  closableCount: number;
  unclosableCount: number;
  limit: number;
  truncated: boolean;
  notice: string;
  error?: string;
}

export function formatFlowCloseError(
  error: unknown,
  fallback = '无法完成连接关闭核对，请稍后重试',
): string {
  const code = (error as { code?: unknown } | null)?.code;
  if (code === 'unsupported') return '当前平台或内核未接入真实连接关闭能力';
  if (code === 'permission_denied' || code === 'mode_restricted') {
    return '当前模式没有关闭连接的权限，原连接状态未改变';
  }
  if (code === 'expired') return '连接关闭预览已过期，请重新核对后重试';
  if (code === 'busy') return '宿主仍在处理上一次连接关闭操作，请稍后再试';
  if (error instanceof Error && error.message.trim()) return error.message.trim();
  if (error && typeof error === 'object' && 'message' in error) {
    const msg = (error as { message?: unknown }).message;
    if (typeof msg === 'string' && msg.trim()) return msg.trim();
  }
  return fallback;
}

export function summarizeFlowCloseReceipt(
  result: FlowCloseResult | null | undefined,
  targetFlowIds: readonly string[],
  options?: { truncated?: boolean; limit?: number },
): MobileFlowCloseResult {
  const expectedIds = [...new Set(targetFlowIds)];
  if (!result || result.state !== 'finished' || !Array.isArray(result.items)) {
    return {
      ok: false,
      closed: 0,
      ended: 0,
      failed: expectedIds.length || 1,
      truncated: options?.truncated,
      inspectedCount: expectedIds.length,
      message: '关闭回执未确认，请刷新连接列表核对',
    };
  }

  let closed = 0;
  let ended = 0;
  let failed = 0;
  let firstFailureReason = '';

  const validOutcomes = new Set<FlowCloseOutcome>([
    'closed',
    'ended',
    'rejected',
    'unknown',
    'stale',
    'not_submitted',
  ]);

  for (const flowId of expectedIds) {
    const matches = result.items.filter((item) => item.flowId === flowId);
    const item = matches.length === 1 ? matches[0] : null;
    if (!item || !validOutcomes.has(item.outcome)) {
      failed += 1;
      if (!firstFailureReason) firstFailureReason = '回执缺少该连接确认，请刷新核对';
      continue;
    }
    if (item.outcome === 'closed') {
      closed += 1;
    } else if (item.outcome === 'ended') {
      ended += 1;
    } else {
      failed += 1;
      if (!firstFailureReason) {
        const reason = typeof item.reason === 'string' ? item.reason.trim() : '';
        firstFailureReason =
          reason ||
          (item.outcome === 'rejected'
            ? '内核拒绝关闭该连接'
            : item.outcome === 'stale'
              ? '连接实例已变化，未执行关闭'
              : item.outcome === 'not_submitted'
                ? '连接关闭请求未提交'
                : '连接关闭结果未确认');
      }
    }
  }

  if (expectedIds.length === 1) {
    if (closed === 1) {
      return { ok: true, closed, ended, failed, message: '已断开该连接' };
    }
    if (ended === 1) {
      return { ok: true, closed, ended, failed, message: '该连接已结束' };
    }
    return {
      ok: false,
      closed,
      ended,
      failed: failed || 1,
      message: firstFailureReason || '断开连接失败',
    };
  }

  if (failed === 0) {
    const totalDone = closed + ended;
    const message = options?.truncated
      ? `已处理当前核对的 ${totalDone} 条连接（列表已截断，窗口外连接未受影响）`
      : closed === 0 && ended > 0
        ? `当前核对的 ${ended} 条连接均已结束`
        : ended > 0
          ? `已关闭 ${closed} 条连接，另有 ${ended} 条已结束`
          : `已关闭当前核对的 ${closed} 条连接`;
    return {
      ok: true,
      closed,
      ended,
      failed,
      truncated: options?.truncated,
      inspectedCount: expectedIds.length,
      message,
    };
  }

  return {
    ok: false,
    closed,
    ended,
    failed,
    truncated: options?.truncated,
    inspectedCount: expectedIds.length,
    message:
      closed + ended > 0
        ? `已处理 ${closed + ended} 条，${failed} 条未确认或断开失败`
        : firstFailureReason || `${failed} 条连接断开失败`,
  };
}

export function resolvePowerOrbTapAction(state: {
  isConnected: boolean;
  isBusy: boolean;
  profileCount: number;
}): 'toggle-power' | 'open-import' {
  if (!state.isConnected && !state.isBusy && state.profileCount === 0) {
    return 'open-import';
  }
  return 'toggle-power';
}

export function summarizeCloseConnectionsOutcome(
  results: ReadonlyArray<PromiseSettledResult<unknown>>,
): { closed: number; failed: number; message: string } {
  let closed = 0;
  let failed = 0;
  for (const res of results) {
    if (
      res.status === 'fulfilled' &&
      !(
        res.value &&
        typeof res.value === 'object' &&
        'closed' in res.value &&
        (res.value as { closed?: unknown }).closed === false
      )
    ) {
      closed += 1;
    } else {
      failed += 1;
    }
  }
  if (failed === 0) {
    return { closed, failed, message: '已关闭全部活动连接' };
  }
  return {
    closed,
    failed,
    message: `已关闭 ${closed} 条，${failed} 条断开失败`,
  };
}

export function isDnsConflictError(err: unknown): boolean {
  if (!err) return false;
  if (typeof err === 'string') {
    const lower = err.toLowerCase();
    return (
      lower.includes('dns_conflict') ||
      lower.includes('conflict') ||
      err.includes('已被其他页面修改') ||
      err.includes('已发生变化')
    );
  }
  if (err instanceof Error) {
    return isDnsConflictError(err.message);
  }
  if (typeof err === 'object') {
    const rec = err as Record<string, unknown>;
    const code = typeof rec.code === 'string' ? rec.code.toLowerCase() : '';
    if (code === 'dns_conflict' || code === 'conflict') return true;
    if (typeof rec.message === 'string' && isDnsConflictError(rec.message)) return true;
    if (typeof rec.error === 'string' && isDnsConflictError(rec.error)) return true;
  }
  return false;
}

export type DnsSavePreconditionResult =
  | { ok: true; expectedDigest: string; baseDns: AppDnsConfig }
  | { ok: false; conflict: boolean; error: string };

export function validateDnsSavePreconditions(params: {
  dnsLoadState: 'idle' | 'loading' | 'loaded' | 'error';
  expectedDigest: string | null | undefined;
  storeDigest: string | null | undefined;
  baseDns: AppDnsConfig | null | undefined;
  dnsLoadError?: string | null;
}): DnsSavePreconditionResult {
  if (params.dnsLoadState !== 'loaded') {
    return {
      ok: false,
      conflict: false,
      error: params.dnsLoadError || '当前有效 DNS 配置尚未加载成功，请先重新加载后再保存',
    };
  }
  const callerDigest = typeof params.expectedDigest === 'string' ? params.expectedDigest.trim() : '';
  if (!callerDigest) {
    return {
      ok: false,
      conflict: false,
      error: '缺少当前 DNS 快照版本，请重新加载后再保存',
    };
  }
  const currentStoreDigest = typeof params.storeDigest === 'string' ? params.storeDigest.trim() : '';
  if (!currentStoreDigest || callerDigest !== currentStoreDigest) {
    return {
      ok: false,
      conflict: true,
      error: 'DNS 配置已被其他页面修改，请重新加载后再保存',
    };
  }
  if (!params.baseDns || typeof params.baseDns !== 'object') {
    return {
      ok: false,
      conflict: false,
      error: '当前有效 DNS 基准配置缺失，请重新加载后再保存',
    };
  }
  return {
    ok: true,
    expectedDigest: callerDigest,
    baseDns: params.baseDns,
  };
}

export function validateBatchCloseInventoryId(
  expectedInventoryId: string | null | undefined,
  pendingInventoryId: string | null | undefined,
): { ok: true; inventoryId: string } | { ok: false; message: string } {
  const expected = typeof expectedInventoryId === 'string' ? expectedInventoryId.trim() : '';
  const pending = typeof pendingInventoryId === 'string' ? pendingInventoryId.trim() : '';
  if (!expected || !pending || expected !== pending) {
    return {
      ok: false,
      message: '连接清单已过期，请重新核对后再关闭',
    };
  }
  return { ok: true, inventoryId: expected };
}

const NON_PROXY_OUTBOUND_TYPES = new Set([
  'direct',
  'block',
  'reject',
  'dns',
  'selector',
  'select',
  'urltest',
  'url_test',
  'url-test',
  'fallback',
  'loadbalance',
  'load_balance',
  'load-balance',
  'relay',
]);

const NON_PROXY_OUTBOUND_TAGS = new Set(['direct', 'block', 'reject', 'dns']);

function isNonProxyOutbound(tag: string, protocol?: string | null): boolean {
  const normTag = tag.trim().toLowerCase();
  if (NON_PROXY_OUTBOUND_TAGS.has(normTag)) return true;
  const normProto = (protocol ?? '').trim().toLowerCase();
  return Boolean(normProto) && NON_PROXY_OUTBOUND_TYPES.has(normProto);
}

// Project only display fields. Never carry connection parameters, history,
// or the live profile's selection into the inactive inventory.
function profileProxyNodes(content: unknown): Map<string, string> | undefined {
  if (!content || typeof content !== 'object') return undefined;
  const record = content as Record<string, unknown>;
  const list = Array.isArray(record.outbounds)
    ? record.outbounds
    : Array.isArray(record.proxies)
      ? record.proxies
      : null;
  if (!list) return undefined;
  const nodes = new Map<string, string>();
  const ambiguous = new Set<string>();
  for (const item of list) {
    if (!item || typeof item !== 'object') continue;
    const obj = item as Record<string, unknown>;
    const tag = obj.tag ?? obj.name;
    if (typeof tag !== 'string' || !tag.trim() || ambiguous.has(tag)) continue;
    const protoObj = obj.protocol;
    const nested = protoObj && typeof protoObj === 'object' ? (protoObj as Record<string, unknown>).type : null;
    const proto = nested ?? obj.type ?? protoObj;
    if (typeof proto !== 'string' || !proto.trim() || NON_PROXY_OUTBOUND_TYPES.has(proto.trim().toLowerCase())) continue;
    if (nodes.has(tag)) {
      nodes.delete(tag);
      ambiguous.add(tag);
    } else {
      nodes.set(tag, proto);
    }
  }
  return nodes;
}

function countProfileProxyNodes(content: unknown): number | undefined {
  return profileProxyNodes(content)?.size;
}

function mobileGroupKind(type: string): MobilePolicyGroup['kind'] {
  const k = type.toLowerCase();
  if (k.includes('url')) return 'URLTEST';
  if (k.includes('fallback')) return 'FALLBACK';
  if (k.includes('balance')) return 'LOADBALANCE';
  if (k === 'relay') return 'RELAY';
  return 'SELECTOR';
}

// Only the saved Zero skeleton. No runtime selection, probe history or active-profile fallback.
function previewGroups(content: unknown): MobilePolicyGroup[] {
  const rows = (content as { outbound_groups?: unknown } | null)?.outbound_groups;
  if (!Array.isArray(rows)) return [];
  const groups: MobilePolicyGroup[] = [];
  for (const row of rows) {
    if (typeof row?.tag !== 'string' || !row.tag.trim()) continue;
    const kind = mobileGroupKind(typeof row.type === 'string' ? row.type : '');
    const items = kind === 'RELAY' ? row.proxies : row.outbounds;
    const members = Array.isArray(items) ? items.filter((tag): tag is string => typeof tag === 'string' && !!tag.trim()) : [];
    groups.push({ name: row.tag, kind, members, selected: '', lastProbeAtMs: 0 });
  }
  return groups;
}

function previewInventory(id: string, revision: number, tags: Map<string, string> | undefined, preferred?: string, content?: unknown) {
  if (!tags?.size) return null;
  const nodes = Array.from(tags, ([tag, protocol]): MobileNodeItem => ({
    tag, id: tag, protocol, transport: '', security: '', delayMs: null, alive: true,
    groups: [], latencyHistory: [], sessionUploadBytes: 0, sessionDownloadBytes: 0,
    todayUploadBytes: 0, todayDownloadBytes: 0,
  }));
  const groups = previewGroups(content);
  const grouped = new Set(groups.flatMap(group => group.members));
  return { id, revision, nodes, groups, ungrouped: nodes.filter(node => !grouped.has(node.tag)),
    selected: preferred && tags.has(preferred) ? preferred : null };
}

function extractReadableLogFields(value: unknown): string | null {
  if (typeof value === 'string') {
    const trimmed = value.trim();
    return trimmed && trimmed !== '[object Object]' ? trimmed : null;
  }
  if (!value || typeof value !== 'object') return null;
  const obj = value as Record<string, unknown>;
  for (const key of ['message', 'error', 'reason', 'detail', 'summary']) {
    const candidate = obj[key];
    if (typeof candidate === 'string' && candidate.trim() && candidate.trim() !== '[object Object]') {
      return candidate.trim();
    }
    if (candidate && typeof candidate === 'object') {
      const nested = extractReadableLogFields(candidate);
      if (nested) return nested;
    }
  }
  if (obj.context && typeof obj.context === 'object') {
    const fromContext = extractReadableLogFields(obj.context);
    if (fromContext) return fromContext;
  }
  try {
    const serialized = JSON.stringify(obj);
    if (serialized && serialized !== '{}' && serialized !== '[]') {
      return serialized.length > 240 ? `${serialized.slice(0, 240)}…` : serialized;
    }
  } catch {
    // Ignore circular or non-serializable fields.
  }
  return null;
}

export function formatMobileLogSummary(message: unknown, fields?: unknown): string {
  if (typeof message === 'string') {
    const trimmed = message.trim();
    if (trimmed && trimmed !== '[object Object]' && !trimmed.includes('[object Object]')) {
      return trimmed;
    }
    const detail = extractReadableLogFields(fields);
    if (trimmed.includes('[object Object]') && trimmed !== '[object Object]') {
      const prefix = trimmed.replace(/\s*[:：]?\s*\[object Object\]\s*$/u, '').trim();
      if (prefix && detail) return `${prefix}：${detail}`;
      if (prefix) return prefix;
    }
    if (detail) return detail;
    return '无详细日志内容';
  }
  if (message && typeof message === 'object') {
    const extracted = extractReadableLogFields(message);
    if (extracted) return extracted;
  }
  const fromFields = extractReadableLogFields(fields);
  if (fromFields) return fromFields;
  return '无详细日志内容';
}

const MOBILE_INTERNAL_ERROR_MESSAGES: Record<string, string> = {
  runtime_stop_failed: '停止代理内核时出现异常，请确认当前连接状态',
  runtime_tun_stop_failed: '关闭 TUN 通道时出现异常，请确认当前连接状态',
  runtime_start_failed: '启动代理内核失败，请检查配置后重试',
  runtime_tun_failed: '创建或挂载 TUN 通道失败，请检查权限后重试',
  runtime_config_invalid: '当前配置存在语法或字段错误，请检查配置内容',
  runtime_feature_disabled: '当前版本内核未启用该协议或功能',
  runtime_system_dns_disallowed: '安全模式不允许使用系统 DNS，请在 DNS 设置中配置远程 DNS',
  runtime_protector_failed: '初始化出站套接字保护失败，请重新授权 VPN 权限',
  runtime_executor_unavailable: '本地内核运行环境初始化失败，请稍后重试',
  runtime_panicked: '代理内核发生异常中断，请尝试重新连接',
  stop_timeout_in_progress: '正在等待代理内核完成退出，请稍候片刻再查看状态',
  start_timeout_in_progress: '代理内核启动耗时较长，请稍候片刻再查看状态',
  previous_runtime_stop_in_progress: '上一次断开操作仍在清理中，请稍候重试',
  result_unknown: '未能确认操作结果，请刷新状态核对',
  not_running: '代理内核当前未运行',
  busy: '当前已有正在进行的连接操作，请稍候再试',
  'vpn-not-authorized': '未授予 VPN 权限或权限已被系统回收',
  'vpn-revoked': 'VPN 权限已被系统回收',
  'vpn-start-failed': '启动 VPN 服务失败，请重试',
  'vpn-establish-failed': '无法建立 VPN 通道，请检查系统网络设置',
  'bundled-kernel-unavailable': '内置代理内核不可用，请重新安装应用',
  'no active proxy config': '尚未导入可用配置',
  'no active proxy config; import or sync a config before enabling system proxy': '请先导入配置文件后再开启系统代理',
};

const BARE_INTERNAL_ERROR_CODE_RE = /^[a-z][a-z0-9]*(?:_[a-z0-9]+)+$/;

function normalizeMobileUserFacingError(message: string): string {
  const trimmed = message.trim();
  if (!trimmed) return '';
  return trimmed
    .replaceAll('配置组合后的 Zero 内核原生校验未通过', '配置内容校验未通过')
    .replaceAll('配置组合后的 Zero 原生校验未通过', '配置内容校验未通过')
    .replaceAll('，已保留旧确认材料', '，未应用新配置')
    .replaceAll('，旧确认材料已保留', '，未应用新配置')
    .replaceAll('；旧确认材料已保留', '，未应用新配置')
    .replaceAll('，已保留旧材料', '，未应用新配置')
    .replaceAll('，旧材料已保留', '，未应用新配置')
    .replaceAll('；旧材料已保留', '，未应用新配置');
}

function normalizeMobileErrorText(raw: string, fallback: string): string {
  const trimmed = normalizeMobileUserFacingError(raw);
  if (!trimmed) return fallback;
  const direct = MOBILE_INTERNAL_ERROR_MESSAGES[trimmed.toLowerCase()];
  if (direct) return direct;
  const colonIdx = trimmed.lastIndexOf(':');
  if (colonIdx >= 0) {
    const tail = trimmed.slice(colonIdx + 1).trim().toLowerCase();
    const mappedTail = MOBILE_INTERNAL_ERROR_MESSAGES[tail];
    if (mappedTail) return mappedTail;
  }
  if (BARE_INTERNAL_ERROR_CODE_RE.test(trimmed)) {
    return fallback;
  }
  return trimmed;
}

export function formatMobileErrorMessage(err: unknown, fallback: string): string {
  if (typeof err === 'string') {
    return normalizeMobileErrorText(err, fallback);
  }
  if (!err || typeof err !== 'object') {
    return fallback;
  }
  const info = getAppErrorInfo(err, fallback);
  const message = typeof info.message === 'string' ? info.message.trim() : '';
  return normalizeMobileErrorText(message, fallback);
}

export interface DisconnectFailureDisposition {
  treatAsDisconnected: boolean;
  toastMessage: string | null;
  openErrorSheet: boolean;
  message: string;
}

export function resolveDisconnectFailureDisposition(input: {
  isConnected: boolean;
  isConnecting: boolean;
  errorMessage: string;
}): DisconnectFailureDisposition {
  if (!input.isConnected && !input.isConnecting) {
    return {
      treatAsDisconnected: true,
      toastMessage: '代理连接已断开',
      openErrorSheet: false,
      message: '',
    };
  }
  return {
    treatAsDisconnected: false,
    toastMessage: null,
    openErrorSheet: true,
    message: input.errorMessage,
  };
}

export interface MobileLivePollingScope {
  traffic: boolean;
  connections: boolean;
  nodes: boolean;
}

export function resolveMobileLivePollingScope(input: {
  isLiveBackend: boolean;
  isConnected: boolean;
  pageVisible: boolean;
  activeTab: string;
  activeRoutePage: string | null;
}): MobileLivePollingScope {
  if (!input.isLiveBackend || !input.isConnected || !input.pageVisible) {
    return { traffic: false, connections: false, nodes: false };
  }
  const route = input.activeRoutePage;
  const traffic =
    route === 'traffic-stats' ||
    route === 'traffic-detail' ||
    (!route &&
      (input.activeTab === 'home' ||
        input.activeTab === 'connections' ||
        input.activeTab === 'settings'));
  const connections =
    route === 'traffic-stats' ||
    route === 'traffic-detail' ||
    route === 'traffic-requests' ||
    route === 'connection-detail' ||
    route === 'connection-app-requests' ||
    route === 'connection-rule-requests' ||
    (!route &&
      (input.activeTab === 'home' ||
        input.activeTab === 'connections' ||
        input.activeTab === 'settings'));
  const nodes =
    route === 'group-detail' ||
    route === 'node-search' ||
    (!route && (input.activeTab === 'home' || input.activeTab === 'nodes'));
  return { traffic, connections, nodes };
}

export function resolveMobileSessionBytes(input: {
  isMobileRuntime: boolean;
  isConnected: boolean;
  captureSessionBytes: number;
  totalBytes: number;
}): number {
  const sessionBytes = Number.isFinite(input.captureSessionBytes)
    ? Math.max(0, input.captureSessionBytes)
    : 0;
  if (!input.isMobileRuntime) {
    return sessionBytes;
  }
  if (!input.isConnected) {
    return 0;
  }
  const totalBytes = Number.isFinite(input.totalBytes) ? Math.max(0, input.totalBytes) : 0;
  return Math.max(sessionBytes, totalBytes);
}

export function resolveMobileConnectionVisualState(input: {
  demoMode: boolean;
  demoConnState: ConnectionVisualState;
  mobileConnecting: boolean;
  guiIsConnecting: boolean;
  guiIsConnected: boolean;
  guiProcessRunning?: boolean;
  guiConnectionState: string | null | undefined;
  platform: Pick<MobilePlatformSnapshot, 'mobile' | 'vpnSupported' | 'kernelState'> | null;
}): ConnectionVisualState {
  if (input.demoMode) return input.demoConnState;
  if (input.mobileConnecting || input.guiIsConnecting) return 'connecting';
  if (input.platform?.mobile && input.platform.vpnSupported) {
    // Power connection tracks the embedded Zero Core proxy runtime (`kernelState === 'ready'`)
    // independently of Android VPN/TUN takeover (`vpnState`), so turning power ON does not
    // require TUN and disabling/revoking TUN leaves an active proxy connected.
    if (input.platform.kernelState !== 'ready') return 'disconnected';
    if (
      input.guiConnectionState !== null &&
      input.guiConnectionState !== undefined &&
      !input.guiIsConnected &&
      input.guiConnectionState !== 'connected'
    ) {
      return 'disconnected';
    }
    return 'connected';
  }
  if (input.guiProcessRunning || input.guiIsConnected || input.guiConnectionState === 'connected') {
    return 'connected';
  }
  return 'disconnected';
}

export function shouldApplyLiveSessionUpdate(input: {
  capturedEpoch: number;
  currentEpoch: number;
  isConnected: boolean;
}): boolean {
  return input.capturedEpoch === input.currentEpoch && input.isConnected;
}

export function isNoActiveProxyConfigMessage(message: string | null | undefined): boolean {
  return (message ?? '').trim().toLowerCase() === 'no active proxy config';
}

export function resolveMobileProxyMode(input: {
  demoMode: boolean;
  demoProxyMode: ProxyMode;
  proxyModeStatus: { currentMode: ProxyMode | null; message?: string | null } | null | undefined;
  hasActiveProfile?: boolean;
  isConnected?: boolean;
}): ProxyMode | null {
  if (input.demoMode) return input.demoProxyMode;
  if (input.proxyModeStatus?.currentMode) {
    return input.proxyModeStatus.currentMode;
  }
  if (
    !input.isConnected &&
    (input.hasActiveProfile === false || isNoActiveProxyConfigMessage(input.proxyModeStatus?.message))
  ) {
    return 'rule';
  }
  return null;
}

export function resolveMobileProxyModeUnconfirmed(input: {
  demoMode: boolean;
  proxyModeStatus: { currentMode: ProxyMode | null; message?: string | null } | null | undefined;
  hasActiveProfile: boolean;
  isConnected: boolean;
}): boolean {
  if (input.demoMode) return false;
  const resolved = resolveMobileProxyMode({
    demoMode: false,
    demoProxyMode: 'rule',
    proxyModeStatus: input.proxyModeStatus,
    hasActiveProfile: input.hasActiveProfile,
    isConnected: input.isConnected,
  });
  if (resolved !== null) return false;
  return (
    (input.proxyModeStatus !== null &&
      input.proxyModeStatus !== undefined &&
      input.proxyModeStatus.currentMode === null) ||
    input.isConnected
  );
}

export function shouldMobilePowerToggleDisconnect(input: {
  isConnected: boolean;
  isConnecting: boolean;
  vpnState: string | null | undefined;
  connectionStage: string | null | undefined;
}): boolean {
  return (
    input.isConnected ||
    input.isConnecting ||
    input.vpnState === 'recovering' ||
    input.vpnState === 'starting' ||
    input.connectionStage === 'recovering' ||
    input.connectionStage === 'stopping'
  );
}

export const UNEXPECTED_DISCONNECT_MESSAGE =
  '代理服务已意外停止（可能被系统后台回收），请重新开启连接';
const UNEXPECTED_DISCONNECT_STORAGE_KEY = 'zero_mobile_v2_was_connected';

export interface UnexpectedDisconnectTransitionInput {
  wasConfirmedConnected: boolean;
  isNowConnected: boolean;
  isNowConnecting?: boolean;
  userInitiatedDisconnect: boolean;
  activeOpKind?: MobilePowerOpKind | null;
  captureChangePending?: boolean;
  backendError?: string | null;
}

export interface UnexpectedDisconnectTransitionResult {
  unexpected: boolean;
  nextConfirmedConnected: boolean;
  nextUserInitiatedDisconnect: boolean;
  message: string | null;
}

export function evaluateUnexpectedDisconnectTransition(
  input: UnexpectedDisconnectTransitionInput,
): UnexpectedDisconnectTransitionResult {
  // A start/rollback can briefly publish a live core before capture commits.
  // Do not arm or report a loss from transitional observations.
  if (input.activeOpKind || input.captureChangePending) {
    return {
      unexpected: false,
      nextConfirmedConnected:
        input.activeOpKind !== 'disconnect' && input.wasConfirmedConnected,
      nextUserInitiatedDisconnect: input.userInitiatedDisconnect,
      message: null,
    };
  }
  if (input.isNowConnected) {
    return {
      unexpected: false,
      nextConfirmedConnected: true,
      nextUserInitiatedDisconnect: false,
      message: null,
    };
  }
  if (input.isNowConnecting) {
    return {
      unexpected: false,
      nextConfirmedConnected: input.wasConfirmedConnected,
      nextUserInitiatedDisconnect: input.userInitiatedDisconnect,
      message: null,
    };
  }
  const userStopped = input.userInitiatedDisconnect;
  if (input.wasConfirmedConnected && !userStopped) {
    const trimmedErr =
      typeof input.backendError === 'string' && input.backendError.trim().length > 0
        ? input.backendError.trim()
        : null;
    const message = trimmedErr
      ? `${UNEXPECTED_DISCONNECT_MESSAGE}（${trimmedErr}）`
      : UNEXPECTED_DISCONNECT_MESSAGE;
    return {
      unexpected: true,
      nextConfirmedConnected: false,
      nextUserInitiatedDisconnect: false,
      message,
    };
  }
  return {
    unexpected: false,
    nextConfirmedConnected: false,
    nextUserInitiatedDisconnect: false,
    message: null,
  };
}

export type MobilePowerOpKind = 'connect' | 'disconnect';

export function resolveMobilePowerOpAction(input: {
  mobileCanDisconnect: boolean;
  activeOpToken: number | null;
  activeOpKind: MobilePowerOpKind | null;
}): 'disconnect' | 'connect' | 'ignore' {
  if (input.mobileCanDisconnect || input.activeOpKind === 'connect') {
    if (input.activeOpKind === 'disconnect') {
      return 'ignore';
    }
    return 'disconnect';
  }
  if (input.activeOpToken !== null) {
    return 'ignore';
  }
  return 'connect';
}

export interface PlatformSnapshotCommitState {
  currentEpoch: number;
  lastCommittedSeq: number;
  platform: MobilePlatformSnapshot | null;
}

export function commitPlatformSnapshot(
  state: PlatformSnapshotCommitState,
  snapshot: MobilePlatformSnapshot,
  expectedEpoch: number,
  requestSeq: number,
): {
  committed: boolean;
  platform: MobilePlatformSnapshot | null;
  lastCommittedSeq: number;
} {
  if (expectedEpoch !== state.currentEpoch || requestSeq < state.lastCommittedSeq) {
    return {
      committed: false,
      platform: state.platform,
      lastCommittedSeq: state.lastCommittedSeq,
    };
  }
  return {
    committed: true,
    platform: snapshot,
    lastCommittedSeq: requestSeq,
  };
}

export const MOBILE_TOAST_DURATION_MS = 3000;

const MOBILE_TOAST_ERROR_RE =
  /失败|超时|未成功|错误|异常|无法|不支持|暂不支持|尚未接入|未确认|未能|无效|为空|请先|请在|请重试|未检测到|未发现|不可用|中断|不能|必须|稍后再试|稍后重试|仅\s*Android|\b(?:error|failed|denied|timeout|invalid)\b/i;
const MOBILE_TOAST_OFF_RE = /^(?:已断开|已停止|已关闭)|(?:已断开|已停止|已关闭|已结束)$/;

export function inferMobileToastTone(message: string): MobileToastTone {
  const trimmed = message.trim();
  if (!trimmed) return 'info';
  if (trimmed === '已连接' || trimmed === '代理连接已建立') return 'success';
  if (MOBILE_TOAST_ERROR_RE.test(trimmed)) return 'error';
  if (MOBILE_TOAST_OFF_RE.test(trimmed)) return 'off';
  return 'info';
}

export function createMobileToastPayload(
  id: number,
  message: string,
  highlightOrOptions?: string | MobileToastOptions,
  explicitTone?: MobileToastTone,
): MobileToast {
  const options: MobileToastOptions =
    typeof highlightOrOptions === 'string'
      ? { highlight: highlightOrOptions }
      : (highlightOrOptions ?? {});
  const tone = explicitTone ?? options.tone ?? inferMobileToastTone(message);
  const highlight = options.highlight;
  return highlight !== undefined ? { id, message, highlight, tone } : { id, message, tone };
}

export function resolveMobileToastIconTone(
  toast: Pick<MobileToast, 'tone' | 'message'>,
): MobileToastIconTone {
  if (toast.tone === 'off' && toast.message.trim() === '代理连接已断开') {
    return 'disconnect';
  }
  return toast.tone;
}

export interface AndroidTunToggleOutcome {
  confirmed: boolean;
  message: string;
  tone: MobileToastTone;
}

export function resolveAndroidTunToggleOutcome(params: {
  desiredEnabled: boolean;
  receipt?: { enabled?: boolean; lastError?: string | null } | null;
  refreshedStatus?: { enabled?: boolean; lastError?: string | null } | null;
  refreshError?: string | null;
}): AndroidTunToggleOutcome {
  const { desiredEnabled, receipt, refreshedStatus, refreshError } = params;
  const successMessage = desiredEnabled ? 'TUN 模式已开启' : 'TUN 模式已关闭';
  const successTone: MobileToastTone = desiredEnabled ? 'info' : 'off';
  const fallbackError = desiredEnabled
    ? '未能确认 TUN 已开启，请重试'
    : '未能确认 TUN 已关闭，请重试';

  // When follow-up status query succeeded, trust the observed runtime state over
  // the earlier command receipt (e.g. Android VPN may be revoked immediately after enable).
  if (!refreshError && refreshedStatus && typeof refreshedStatus.enabled === 'boolean') {
    if (refreshedStatus.enabled === desiredEnabled) {
      return { confirmed: true, message: successMessage, tone: successTone };
    }
    return {
      confirmed: false,
      message: refreshedStatus.lastError || receipt?.lastError || fallbackError,
      tone: 'error',
    };
  }

  // Only retain the confirmed command receipt when follow-up status query failed or returned no state.
  if (receipt && typeof receipt.enabled === 'boolean') {
    if (receipt.enabled === desiredEnabled) {
      return { confirmed: true, message: successMessage, tone: successTone };
    }
    return {
      confirmed: false,
      message: receipt.lastError || refreshedStatus?.lastError || refreshError || fallbackError,
      tone: 'error',
    };
  }

  return {
    confirmed: false,
    message: refreshedStatus?.lastError || refreshError || fallbackError,
    tone: 'error',
  };
}

export function projectMobileProfile(config: ProxyConfig, activeId: string | null): MobileProfileItem {
  const source = config.subscription;
  return {
    id: config.id, revision: config.revision, name: config.name, kind: source ? 'subscription' : 'local', url: source?.url,
    hasContent: config.content != null,
    routingState: source?.routingState,
    importFailed: !config.managedSource && config.content == null && Boolean(source?.lastError),
    mainDownload: mainDownloadLabel(source?.lastMainDownload, source?.lastError ? undefined : source?.lastParsedSource),
    syncFailure: [source?.lastError && (knownSyncFailure(source.lastErrorReason) || source.lastErrorReason === 'refresh_rollback') &&
      syncFailureLabel(source.lastErrorReason, source.lastErrorDetail),
      source?.lastError && source.lastErrorReason === 'subscription_parse' && nodeIssueLabel(source.lastErrorDetail, 'blocking'),
      source?.nodeWarning && nodeWarningLabel(source.nodeWarning),
      source?.nodeWarning && nodeIssueLabel(source.nodeWarning, 'advisory')].filter(Boolean).join(' ') || undefined,
    nodeCount: source?.nodeCount ?? countProfileProxyNodes(config.content) ?? 0,
    autoUpdateHours: source?.enabled && source.updateIntervalSecs > 0 ? Math.round(source.updateIntervalSecs / 3600) : undefined,
    autoUpdatePaused: source?.enabled === false,
    subscriptionPending: Boolean(source?.pendingApply || subscriptionHistory(source)?.unknown),
    usedBytes: source?.usedBytes ?? undefined,
    userAgent: source?.userAgent ?? undefined,
    subscriptionFormat: source?.format,
    cachedAgent: source?.contentSha256 && !source.userAgent?.trim() ? source.lastResolvedUserAgent ?? undefined : undefined,
    useProxy: source?.useProxy ?? undefined,
    websiteUrl: source?.websiteUrl ?? undefined, hasDecryptPassword: source?.hasDecryptPassword,
    probeAfterUpdate: source?.probeAfterUpdate ?? undefined,
    sendDeviceId: source?.sendDeviceId ?? undefined, preserveRules: config.preserveRules ?? undefined,
    dnsPreference: config.dnsPreference ?? undefined, fetchSiteIcon: source?.fetchSiteIcon ?? undefined,
    siteIconDataUrl: source?.siteIconDataUrl ?? null, uploadBytes: source?.uploadBytes ?? undefined,
    downloadBytes: source?.downloadBytes ?? undefined,
    totalBytes: source?.totalBytes ?? undefined, expireAtUnixMs: source?.expireAtUnixMs ?? undefined,
    updatedAtMs: config.updatedAtUnixMs, createdAtMs: config.createdAtUnixMs,
    lastSyncAtMs: source?.lastUpdatedAtUnixMs ?? null,
    active: config.id === activeId, subscriptionId: source ? config.id : undefined,
  };
}

// Deliberately never forward a host error string to a sheet, history or toast.
function ruleFailureLabel(reason: unknown): string | undefined {
  switch (reason) {
    case 'rule_transport': return '必要规则集传输失败，请检查网络连接。';
    case 'rule_http_transient': return '规则服务器暂时无法提供规则集。';
    case 'rule_http': return '规则服务器响应异常，请核对规则来源。';
    case 'rule_convert': return '必要规则集转换失败，请核对来源格式。';
    case 'rule_compile': return '必要规则集编译失败。';
    case 'rule_publish': return '必要规则集发布失败。';
    case 'subscription_rules': return '必要规则集同步失败，具体原因未确认。';
  }
}

function knownSyncFailure(reason: unknown) {
  return downloadFailure(reason) || reason === 'subscription_parse' || ruleFailureLabel(reason) !== undefined ||
    reason === 'kernel_config_schema' || reason === 'kernel_dns_validation' || reason === 'subscription_candidate';
}

function syncFailureLabel(reason: unknown, detail?: unknown): string {
  const specific = subscriptionDetail(reason, detail, ruleFailureLabel(reason) !== undefined);
  if (specific) return specific;
  switch (reason) {
    case 'subscription_download': case 'subscription_http': return '主订阅下载失败。';
    case 'provider_download': case 'provider_http': return '提供者下载失败。';
    case 'subscription_parse': return '订阅解析失败，请检查来源格式。';
    case 'kernel_config_schema': return '候选配置结构未通过内核校验。';
    case 'kernel_dns_validation': return '候选配置的 DNS 设置未通过内核校验。';
    case 'subscription_candidate':
      return '候选配置未通过内核校验，请检查来源或等待兼容更新。';
    case 'refresh_rollback': return '更新未生效，已恢复原内容。';
    default: return ruleFailureLabel(reason) ?? '同步失败，具体原因不可确认。';
  }
}

function downloadFailure(reason: unknown) {
  return reason === 'subscription_download' || reason === 'subscription_http' ||
    reason === 'provider_download' || reason === 'provider_http' ||
    reason === 'rule_transport' || reason === 'rule_http_transient';
}

function hasSubscriptionNodes(config: ProxyConfig) {
  const count = config.subscription?.nodeCount;
  const actual = countProfileProxyNodes(config.content);
  return Number.isSafeInteger(count) && (count ?? 0) > 0 && (actual ?? 0) > 0;
}

function subscriptionProgressRequestId(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), n => n.toString(16).padStart(2, '0')).join('');
}

function launchProgressLabel(progress: SubscriptionProgress): string {
  switch (progress.stage) {
    case 'fetching_config': return '正在加载配置文件…';
    case 'parsing_config': return '正在解析配置…';
    case 'loading_rules': return `正在加载规则集（${progress.completed}/${progress.total}）…`;
    case 'saving_config': return '正在校验并保存配置…';
    case 'applying_config': return '正在应用配置…';
  }
}

const INVALID_PROBE_OUTBOUND_TAGS = new Set([
  'direct',
  'block',
  'reject',
  'blackhole',
  'dns',
  'dns-out',
]);

export function resolveNodeProbeTargets(params: {
  groupName?: string;
  targetTags?: string[];
  groups: MobilePolicyGroup[];
  nodes: MobileNodeItem[];
}): string[] {
  const { groupName, targetTags, groups, nodes } = params;
  const groupByName = new Map(groups.map((g) => [g.name, g]));
  const nodeTagSet = new Set(nodes.map((n) => n.tag));
  const seen = new Set<string>();
  const visitedGroups = new Set<string>();
  const resolved: string[] = [];

  const pushLeaf = (rawTag: unknown, requireKnownNode: boolean) => {
    const tag = typeof rawTag === 'string' ? rawTag.trim() : '';
    if (!tag || seen.has(tag)) return;
    if (INVALID_PROBE_OUTBOUND_TAGS.has(tag.toLowerCase())) return;
    if (groupByName.has(tag)) return;
    if (requireKnownNode && nodeTagSet.size > 0 && !nodeTagSet.has(tag)) {
      return;
    }
    seen.add(tag);
    resolved.push(tag);
  };

  const collectFromGroup = (name: string) => {
    if (visitedGroups.has(name)) return;
    visitedGroups.add(name);
    const group = groupByName.get(name);
    if (!group) return;
    for (const item of group.members) {
      const tag = typeof item === 'string' ? item.trim() : '';
      if (!tag) continue;
      if (INVALID_PROBE_OUTBOUND_TAGS.has(tag.toLowerCase())) continue;
      if (groupByName.has(tag)) {
        collectFromGroup(tag);
        continue;
      }
      pushLeaf(tag, true);
    }
  };

  if (Array.isArray(targetTags)) {
    for (const item of targetTags) {
      const tag = typeof item === 'string' ? item.trim() : '';
      if (!tag) continue;
      if (groupByName.has(tag)) {
        collectFromGroup(tag);
        continue;
      }
      pushLeaf(tag, false);
    }
    return resolved;
  }

  if (groupName) {
    collectFromGroup(groupName);
    return resolved;
  }

  for (const node of nodes) {
    pushLeaf(node.tag, false);
  }
  return resolved;
}

export function resolveNodeProbeBannerState(
  probe: Pick<MobileProbeState, 'running' | 'aborted' | 'terminalState' | 'done' | 'total'>,
  localAborted = false,
): { isAborted: boolean; title: string } {
  if (probe.running) {
    return { isAborted: false, title: '正在测速' };
  }
  if (
    localAborted ||
    probe.aborted ||
    probe.terminalState === 'aborted' ||
    probe.terminalState === 'invalidated'
  ) {
    return { isAborted: true, title: '已中止测速' };
  }
  if (probe.terminalState === 'failed') {
    return {
      isAborted: false,
      title: probe.total > 0 && probe.done >= probe.total ? '测速完成 · 全部超时' : '测速失败',
    };
  }
  if (probe.terminalState === 'timed_out') {
    return { isAborted: false, title: '测速超时' };
  }
  if (probe.total > 0 && probe.done < probe.total && probe.terminalState == null) {
    return { isAborted: true, title: '已中止测速' };
  }
  return { isAborted: false, title: '测速完成' };
}

export function resolveMobileSystemProxySupported(
  platform: Pick<MobilePlatformSnapshot, 'mobile' | 'systemProxySupported'> | null | undefined,
  demoMode = false,
): boolean {
  if (demoMode) return true;
  if (typeof platform?.systemProxySupported === 'boolean') {
    return platform.systemProxySupported;
  }
  return !platform?.mobile;
}

export function resolveAndroidSystemProxyToggleOutcome(params: {
  desiredEnabled: boolean;
  receipt?: { enabled?: boolean; host?: string | null; port?: number | null } | null;
  refreshedEnabled?: boolean | null;
  refreshError?: string | null;
}): AndroidTunToggleOutcome {
  const {
    desiredEnabled,
    receipt,
    refreshedEnabled,
    refreshError,
  } = params;
  const successMessage = desiredEnabled ? '系统代理已开启' : '系统代理已关闭';
  const successTone: MobileToastTone = desiredEnabled ? 'info' : 'off';
  const fallbackError = desiredEnabled
    ? '未能确认系统代理已开启，请重试'
    : '未能确认系统代理已关闭，请重试';

  if (!refreshError && typeof refreshedEnabled === 'boolean') {
    if (refreshedEnabled === desiredEnabled) {
      return { confirmed: true, message: successMessage, tone: successTone };
    }
    return { confirmed: false, message: fallbackError, tone: 'error' };
  }

  if (receipt && typeof receipt.enabled === 'boolean') {
    if (receipt.enabled === desiredEnabled) {
      return { confirmed: true, message: successMessage, tone: successTone };
    }
    return { confirmed: false, message: refreshError || fallbackError, tone: 'error' };
  }

  return { confirmed: false, message: refreshError || fallbackError, tone: 'error' };
}

export function shouldAutoActivateImportedSubscription(params: {
  targetProxyConfigId?: string | null;
  profiles: ReadonlyArray<Pick<MobileProfileItem, 'active'>>;
  isConnected: boolean;
}): boolean {
  const targetId = typeof params.targetProxyConfigId === 'string'
    ? params.targetProxyConfigId.trim()
    : '';
  if (!targetId) return false;
  return !params.profiles.some((p) => p.active);
}

export function resolveFallbackActivatableProfileId(
  profiles: ReadonlyArray<Pick<MobileProfileItem, 'id' | 'active' | 'importFailed' | 'subscriptionPending' | 'hasContent' | 'routingState'>>,
): string | null {
  if (profiles.some((p) => p.active)) return null;
  const candidate = profiles.find((p) => p.routingState == null && !p.importFailed && !p.subscriptionPending && p.hasContent !== false &&
    typeof p.id === 'string' && p.id.trim().length > 0);
  return candidate ? candidate.id.trim() : null;
}

export function isAutomaticPolicyGroupKind(kind: string | null | undefined): boolean {
  const normalized = (kind ?? '').trim().toLowerCase().replace(/[\s_-]+/g, '');
  return (
    normalized === 'urltest' ||
    normalized === 'fallback' ||
    normalized === 'loadbalance'
  );
}

export function resolveNextProgressToastState(
  current: MobileToast | null,
  nextToastId: () => number,
  key: string,
  message: string,
  percent?: number | null,
  stage?: SubscriptionSyncStage | string,
): MobileToast {
  const incomingPercent =
    typeof percent === 'number' && Number.isFinite(percent)
      ? Math.max(0, Math.min(100, Math.round(percent)))
      : null;

  if (current?.persistentKey === key && current.tone === 'progress' && !current.justCompleted) {
    const prevPercent =
      typeof current.progressPercent === 'number' && Number.isFinite(current.progressPercent)
        ? current.progressPercent
        : null;
    // Monotonic progress within the same persistent progress toast:
    // once determinate progress starts, never jump backwards or flicker back to indeterminate.
    const nextPercent =
      prevPercent != null && incomingPercent != null
        ? Math.max(prevPercent, incomingPercent)
        : (incomingPercent ?? prevPercent);
    const nextStage = stage ?? current.progressStage;
    const stageChanged =
      stage !== undefined
        ? current.progressStage !== stage
        : current.progressStage !== undefined || current.message !== message;
    return {
      ...current,
      tone: 'progress',
      message,
      highlight: undefined,
      progressPercent: nextPercent,
      progressStage: nextStage,
      justCompleted: false,
      messageSeq: stageChanged ? (current.messageSeq ?? 0) + 1 : (current.messageSeq ?? 1),
    };
  }

  return {
    id: nextToastId(),
    message,
    tone: 'progress',
    persistentKey: key,
    progressPercent: incomingPercent,
    progressStage: stage,
    justCompleted: false,
    messageSeq: 1,
  };
}

export function formatSubscriptionSyncStageLabel(
  payload: Pick<SubscriptionSyncProgressPayload, 'stage' | 'completed' | 'total'>,
  mode: 'import' | 'update' = 'import',
): string {
  switch (payload.stage) {
    case 'fetching_config':
      return '正在加载配置文件…';
    case 'parsing_config':
      return '正在解析配置文件…';
    case 'loading_rules':
      if (
        typeof payload.total === 'number' &&
        Number.isFinite(payload.total) &&
        payload.total > 0 &&
        typeof payload.completed === 'number' &&
        Number.isFinite(payload.completed) &&
        payload.completed >= 0
      ) {
        const done = Math.min(Math.round(payload.completed), Math.round(payload.total));
        return `正在加载规则 ${done}/${Math.round(payload.total)}`;
      }
      return '正在加载规则…';
    case 'applying_config':
      return '正在校验并保存配置…';
    case 'completed':
      return mode === 'update' ? '订阅更新成功' : '配置添加成功';
  }
}

export interface MobileUptimeInput {
  demoMode: boolean;
  demoUptimeSec: number;
  isConnected: boolean;
  startedAtUnixMs?: number | null;
  uptimeMs?: number | null;
  fallbackConnectedAtMs?: number | null;
  fallbackTickSec: number;
  nowMs: number;
}

export function resolveMobileUptimeSeconds(input: MobileUptimeInput): number {
  if (input.demoMode) return input.demoUptimeSec;
  if (!input.isConnected) return 0;
  if (
    typeof input.startedAtUnixMs === 'number' &&
    Number.isFinite(input.startedAtUnixMs) &&
    input.startedAtUnixMs > 0
  ) {
    return Math.max(0, Math.floor((input.nowMs - input.startedAtUnixMs) / 1000));
  }
  if (
    typeof input.fallbackConnectedAtMs === 'number' &&
    Number.isFinite(input.fallbackConnectedAtMs) &&
    input.fallbackConnectedAtMs > 0
  ) {
    return Math.max(0, Math.floor((input.nowMs - input.fallbackConnectedAtMs) / 1000));
  }
  if (
    typeof input.uptimeMs === 'number' &&
    Number.isFinite(input.uptimeMs) &&
    input.uptimeMs > 0
  ) {
    return Math.max(Math.floor(input.uptimeMs / 1000), input.fallbackTickSec);
  }
  return input.fallbackTickSec;
}

export interface VisibilityIntervalController {
  sync(): void;
  isRunning(): boolean;
  stop(): void;
}

export interface VisibilityIntervalEnv {
  isVisible(): boolean;
  setInterval(fn: () => void, ms: number): number;
  clearInterval(id: number): void;
}

export function createVisibilityPausedInterval(
  callback: () => void,
  intervalMs: number,
  env?: VisibilityIntervalEnv,
): VisibilityIntervalController {
  const runtime: VisibilityIntervalEnv = env ?? {
    isVisible: () => typeof document === 'undefined' || document.visibilityState === 'visible',
    setInterval: (fn, ms) => window.setInterval(fn, ms),
    clearInterval: (id) => window.clearInterval(id),
  };
  let timerId: number | null = null;
  let stopped = false;

  const stopTimer = () => {
    if (timerId !== null) {
      runtime.clearInterval(timerId);
      timerId = null;
    }
  };

  const sync = () => {
    if (stopped) {
      stopTimer();
      return;
    }
    if (runtime.isVisible()) {
      if (timerId === null) {
        timerId = runtime.setInterval(callback, intervalMs);
      }
    } else {
      stopTimer();
    }
  };

  sync();

  return {
    sync,
    isRunning: () => timerId !== null,
    stop: () => {
      stopped = true;
      stopTimer();
    },
  };
}

function hasTauriBackend(): boolean {
  if (!browser) return false;
  return '__TAURI_INTERNALS__' in window;
}

async function loadMobileDnsEditSnapshot(): Promise<{ dns: AppDnsConfig; digest: string }> {
  const snapshot = await getDnsEditSnapshot();
  if (!snapshot || typeof snapshot.digest !== 'string' || !snapshot.digest.trim() || !snapshot.config) {
    throw new Error('后端未返回有效的 DNS 编辑快照');
  }
  return { dns: { enabled: !snapshot.disabled, config: snapshot.config, dnsHijack: snapshot.dnsHijack }, digest: snapshot.digest };
}

const DEV_DEMO_ALLOWED = import.meta.env.DEV;

class MobileV2AppStore {
  readonly canToggleDemo = DEV_DEMO_ALLOWED;
  readonly sniffingSupported = true;

  // Demo / preview state (compiled & available ONLY in DEV builds; store-layer only)
  private _demoMode = $state(false);
  get demoMode(): boolean {
    return this._demoMode;
  }
  set demoMode(value: boolean) {
    this._demoMode = value;
    this.syncRuntimeContextRevision();
  }
  platform = $state<MobilePlatformSnapshot | null>(null);
  initialized = $state(false);
  bootstrapError = $state<string | null>(null);
  bootstrapping = $state(false);
  loading = $state(false);
  inlineStatusHint = $state<string | null>(null);
  lastActionError = $state<string | null>(null);

  // Monotonic runtime context revision (immune to same-batch A -> B -> A oscillation)
  private _runtimeContextRevision = $state(0);
  private runtimeContextTrackingReady = false;
  private lastRuntimeContextFingerprint = '';
  private runtimeContextListeners = new Set<(revision: number) => void>();

  get runtimeContextRevision(): number {
    return this._runtimeContextRevision;
  }

  subscribeRuntimeContextChange(listener: (revision: number) => void): () => void {
    this.runtimeContextListeners.add(listener);
    return () => {
      this.runtimeContextListeners.delete(listener);
    };
  }

  private computeRuntimeContextFingerprint(): string {
    const isLiveBackend = !this._demoMode;
    const isConnected = this.isConnected;
    const proxyMode = this.proxyMode;
    const tunEnabled = this.tunEnabled;
    const systemProxyEnabled = this.systemProxyEnabled;
    const connection = guiState.connection;
    const connectionError = guiState.connectionError;
    const tunStatus = guiState.tunStatus;
    const tunStatusError = guiState.tunStatusError;
    const hostDnsState = tunStatus?.hostDns?.state;
    const activeProfileId = this.activeProfile?.id ?? null;
    const tunActiveConfirmed = Boolean(
      isLiveBackend &&
        !connectionError &&
        !tunStatusError &&
        connection?.coreAvailable === true &&
        tunStatus?.enabled === true &&
        tunStatus.healthy === true &&
        tunStatus.autoRoute === true &&
        hostDnsState !== 'error',
    );
    return [
      isLiveBackend ? 'live' : 'demo',
      this.connectionState,
      isConnected ? 'connected' : 'disconnected',
      tunActiveConfirmed ? 'tun-confirmed' : 'tun-unconfirmed',
      `mode:${proxyMode ?? 'unconfirmed'}`,
      `tun:${tunEnabled ? 'on' : 'off'}`,
      `sysproxy:${systemProxyEnabled ? 'on' : 'off'}`,
      `core:${connection?.coreAvailable ? 'ok' : 'no'}:${connection?.processState ?? 'none'}`,
      `connErr:${connectionError ? '1' : '0'}`,
      `tunErr:${tunStatusError ? '1' : '0'}`,
      `pid:${connection?.processPid ?? 'none'}`,
      `started:${connection?.startedAtUnixMs ?? 'none'}`,
      `netgen:${tunStatus?.networkGeneration ?? 'none'}`,
      `profile:${activeProfileId ?? 'none'}`,
    ].join('|');
  }

  private syncRuntimeContextRevision(): void {
    if (!this.runtimeContextTrackingReady) return;
    const nextFingerprint = this.computeRuntimeContextFingerprint();
    if (nextFingerprint === this.lastRuntimeContextFingerprint) {
      return;
    }
    this.lastRuntimeContextFingerprint = nextFingerprint;
    const nextRevision = this._runtimeContextRevision + 1;
    this._runtimeContextRevision = nextRevision;
    for (const listener of this.runtimeContextListeners) {
      try {
        listener(nextRevision);
      } catch {
        // Keep runtime context listeners isolated
      }
    }
  }

  // Android native system integration state
  autoStartSupported = $state(false);
  autoStartBackgroundLaunchRestricted = $state(false);
  batteryOptimizationSupported = $state(false);
  ignoringBatteryOptimizations = $state(false);
  oemAutoStartSettingsSupported = $state(false);
  oemBatterySettingsSupported = $state(false);
  oemLabel = $state<string | null>(null);
  lastBatterySettingsTarget = $state<'oem' | 'system_battery' | 'app_details' | null>(null);
  notificationPermissionStatus = $state<MobilePermissionStatus>('unsupported');

  // Connection & runtime state
  private _demoConnState = $state<ConnectionVisualState>('connected');
  get demoConnState(): ConnectionVisualState {
    return this._demoConnState;
  }
  set demoConnState(value: ConnectionVisualState) {
    this._demoConnState = value;
    this.syncRuntimeContextRevision();
  }
  demoUptimeSec = $state(2 * 3600 + 13 * 60 + 57);
  private _demoProxyMode = $state<ProxyMode>('rule');
  get demoProxyMode(): ProxyMode {
    return this._demoProxyMode;
  }
  set demoProxyMode(value: ProxyMode) {
    this._demoProxyMode = value;
    this.syncRuntimeContextRevision();
  }
  private _demoSystemProxyEnabled = $state(false);
  get demoSystemProxyEnabled(): boolean {
    return this._demoSystemProxyEnabled;
  }
  set demoSystemProxyEnabled(value: boolean) {
    this._demoSystemProxyEnabled = value;
    this.syncRuntimeContextRevision();
  }
  private _demoTunEnabled = $state(true);
  get demoTunEnabled(): boolean {
    return this._demoTunEnabled;
  }
  set demoTunEnabled(value: boolean) {
    this._demoTunEnabled = value;
    this.syncRuntimeContextRevision();
  }

  // Local settings state (synced to AppConfig / ProfileSettings when backend is present)
  profileSettingsSnapshot = $state<ProfileSettings | null>(null);
  private demoEditedSections = $state<string[]>([]);
  localProxyHost = $state(DEFAULT_LOCAL_PROXY_HOST);
  mixedPort = $state(DEFAULT_LOCAL_PROXY_PORT);
  urlTestUrl = $state(DEFAULT_URL_TEST_URL);
  urlTestToleranceMs = $state(DEFAULT_URL_TEST_TOLERANCE_MS);
  autoConnectEnabled = $state(false);
  tunMtu = $state(DEFAULT_TUN_MTU);
  tunCustomBypassRules = $state<string[]>([]);
  dnsMode = $state<DnsMode>('fake_ip');
  remoteDns = $state('https://cloudflare-dns.com/dns-query');
  directDns = $state('');
  nodeDns = $state('https://dns.alidns.com/dns-query');
  dnsAddressFamily = $state<DnsAddressFamilyPolicy>('prefer_ipv4');
  dnsFakeIpExcludeDomains = $state<string[]>([]);
  dnsLoadState = $state<'idle' | 'loading' | 'loaded' | 'error'>('idle');
  dnsLoadError = $state<string | null>(null);
  dnsEffectiveDigest = $state<string | null>(null);
  dnsAppConfig = $state<AppDnsConfig | undefined>(undefined);
  ipv6Enabled = $state(false);
  tunSniffEnabled = $state(true);
  tunSniffOverrideDestination = $state(true);
  get sniffEnabled(): boolean {
    return this.tunSniffEnabled;
  }
  tunBypassLan = $state(true);
  autoStartEnabled = $state(false);
  nodeIconStyle = $state<NodeIconStyle>('letter');
  nodeLayout = $state<NodeLayout>('grid');
  nodeSize = $state<NodeSize>('standard');
  connectionDogStyle = $state<ConnectionDogStyle>('yellow');
  connectionsFilterMode = $state<'app' | 'rule' | 'request'>('app');
  connectionsSortMode = $state<ConnectionSortMode>('latest');
  connectionsTrafficSortDir = $state<ConnectionTrafficDirection>('desc');
  trafficStatsPeriod = $state<TrafficStatsPeriod>('today');
  trafficStatsDimension = $state<TrafficStatsDimension>('node');
  trafficCustomStartDate = $state('');
  trafficCustomEndDate = $state('');
  private prevConnectionSamples = new Map<string, ConnectionThroughputSample>();
  nodeSort = $state<NodeSortBy>('latency');
  connProtocolFilter = $state<ConnProtocolFilter>('all');
  appBypassMode = $state<AppBypassMode>('all');
  // Choosing a tab with no apps is local intent, not a VPN policy change.
  private emptyBypassChoice = $state<AppBypassChoice>('direct');
  get appBypassChoice(): AppBypassChoice {
    return this.appBypassMode === 'all' ? this.emptyBypassChoice : this.appBypassMode;
  }

  selectedBypassPackages = $state<string[]>([]);
  installedApps = $state<InstalledAndroidApp[]>([]);
  installedAppsState = $state<'idle' | 'loading' | 'loaded' | 'error' | 'unsupported'>('idle');
  installedAppsError = $state<string | null>(null);
  installedAppsByPackage = $derived.by(() => {
    const map = new Map<string, InstalledAndroidApp>();
    for (const app of this.installedApps) {
      const key = app.packageName.trim().toLowerCase();
      if (key) map.set(key, app);
    }
    return map;
  });
  appBypassSaving = $state(false);
  appBypassApplying = $state(false);
  private appBypassPendingApply = $state(false);
  private appBypassAppliedFingerprint = $state<string | null>(null);
  private appBypassSaveSeq = 0;
  bypassApps = $state<MobileBypassAppItem[]>([]);
  private mobileOpSeq = 0;
  private activeMobileOpToken = $state<number | null>(null);
  private activeMobileOpKind = $state<MobilePowerOpKind | null>(null);
  private get mobileConnecting(): boolean {
    return this.activeMobileOpToken !== null;
  }

  // Domain collections (backed by real Tauri commands or demoMode)
  private _profiles = $state<MobileProfileItem[]>([]);
  get profiles(): MobileProfileItem[] {
    return this._profiles;
  }
  set profiles(value: MobileProfileItem[]) {
    this._profiles = value;
    this.syncRuntimeContextRevision();
  }
  nodes = $state<MobileNodeItem[]>([]);
  private preview = $state.raw<ReturnType<typeof previewInventory>>(null);
  private previewRequest = 0;
  private nodePreferences = new SvelteMap<string, { revision: number; tag: string }>();

  get nodePreview() {
    const view = this.preview;
    return view && this.profiles.some(p => !p.active && p.id === view.id && p.revision === view.revision) ? view : null;
  }

  closeNodePreview() {
    this.previewRequest++;
    this.preview = null;
  }

  private bindNodePreview(config: ProxyConfig) {
    const count = config.subscription?.nodeCount;
    const tags = Number.isSafeInteger(count) && (count ?? 0) > 0 ? profileProxyNodes(config.content) : undefined;
    this.matchNodePreview(config.id, config.revision, tags, config.content);
  }

  private matchNodePreview(id: string, revision: number, tags: Map<string, string> | undefined, content?: unknown) {
    const choice = this.nodePreferences.get(id);
    if (choice && choice.revision > revision) return;
    const view = previewInventory(id, revision, tags, choice?.tag, content);
    this.preview = view;
    if (view?.selected) this.nodePreferences.set(id, { revision, tag: view.selected });
    else this.nodePreferences.delete(id);
  }

  private reconcilePreview(configs: ProxyConfig[]) {
    const view = this.preview;
    if (!view) return;
    const row = this.profiles.find(p => p.id === view.id);
    if (!row || row.active) return this.closeNodePreview();
    const next = configs.find(c => c.id === view.id && c.revision === row.revision);
    if (next && !next.managedSource && next.revision > view.revision) this.bindNodePreview(next);
  }

  async previewProfile(id: string) {
    const request = ++this.previewRequest;
    const config = await getProxyConfig(id).catch(() => null);
    if (request !== this.previewRequest) return;
    const row = this.profiles.find(p => p.id === id);
    if (!config || config.id !== id || !row || row.active || config.managedSource || !config.subscription ||
        (row.url != null && row.url !== config.subscription.url) ||
        !Number.isSafeInteger(config.revision) || config.revision < (row.revision ?? 1)) {
      this.showToast('配置已变化，请刷新后重试', { tone: 'info' });
      return;
    }
    this.acceptConfigReceipt(config);
    if (this.preview?.id !== id || this.preview.revision !== config.revision) this.bindNodePreview(config);
    if (!this.preview) this.showToast('该配置暂无可预选的节点', { tone: 'info' });
  }

  preselectNode(id: string, revision: number, tag: string) {
    const view = this.nodePreview;
    if (!view || view.id !== id || view.revision !== revision || !view.nodes.some(n => n.tag === tag)) return false;
    this.nodePreferences.set(id, { revision, tag });
    this.preview = { ...view, selected: tag };
    this.showToast('仅预选，当前出口未改变', { tone: 'info' });
    return true;
  }

  get flatPreference() {
    const profile = this.explicitActiveProfile;
    if (!profile || this.demoMode || this.groups.length || this.nodePreview) return null;
    const choice = this.nodePreferences.get(profile.id);
    return choice && choice.revision === profile.revision ? choice.tag : null;
  }

  private async preselectFlatNode(tag: string) {
    // No selector means there is no live switch command. Keep the preference
    // separate from currentNode and recheck membership against this exact row.
    const profile = this.explicitActiveProfile;
    if (!profile || this.nodePreview || !this.nodes.some(n => n.tag === tag)) return;
    const config = await getProxyConfig(profile.id).catch(() => null);
    if (!config || config.id !== profile.id || config.revision !== profile.revision || this.groups.length ||
        this.nodePreview || this.explicitActiveProfile?.id !== profile.id ||
        this.explicitActiveProfile.revision !== config.revision || !profileProxyNodes(config.content)?.has(tag)) {
      this.showToast('配置已变化，请刷新后重试', { tone: 'info' });
      return;
    }
    this.nodePreferences.set(profile.id, { revision: config.revision, tag });
    this.showToast('仅预选，当前出口未改变', { tone: 'info' });
  }

  groups = $state<MobilePolicyGroup[]>([]);
  rules = $state<ProjectedRouteRule[]>([]);
  rulesProjection = $state<ActiveProfileRulesProjection>(createEmptyRulesProjection());
  rulesLoadState = $state<'idle' | 'loading' | 'ready' | 'error'>('idle');
  rulesLoadError = $state<string | null>(null);
  rulesLoadWarning = $state<string | null>(null);
  private rulesRefreshSeq = 0;
  private rulesInFlightToken = 0;
  private rulesProjectionOwner: { profileId: string | null; revision: number | null } | null = null;
  private rulesViewStateMap = new Map<
    number,
    {
      activeView: 'groups' | 'routes';
      groupQuery: string;
      routeQuery: string;
      policyFilter: 'all' | 'auto' | 'direct' | 'reject' | 'dns' | 'other';
      visibleRouteCount: number;
      scrollTop: number;
    }
  >();
  connections = $state<MobileConnectionItem[]>([]);
  logs = $state<MobileLogItem[]>([]);
  activeGroupName = $state('自动选择');

  // Traffic history (bytes/s)
  demoDownSeries = $state<number[]>([]);
  demoUpSeries = $state<number[]>([]);
  demoSessionDownBytes = $state(0);
  demoSessionUpBytes = $state(0);
  demoTodayDownBytes = $state(0);
  demoTodayUpBytes = $state(0);
  private demoInitialConnectionCount = 0;
  private demoBaseConnections: MobileConnectionItem[] = [];
  private demoConnectionCountsFn:
    | ((
        mode: ProxyMode,
        remainingCount?: number,
        initialCount?: number,
      ) => { total: number; proxy: number; direct: number })
    | null = null;
  private demoConnectionsForModeFn:
    | ((mode: ProxyMode, base?: MobileConnectionItem[]) => MobileConnectionItem[])
    | null = null;
  private demoBypassPackages: Set<string> | null = null;

  // Probe state
  probe = $state<MobileProbeState>({
    running: false,
    aborted: false,
    terminalState: null,
    groupName: '自动选择',
    scopeGroupName: null,
    done: 0,
    total: 0,
    activeJobId: null,
    pendingTags: [],
    statusByTag: {},
  });
  private pendingProbeTagSet = $derived(new Set(this.probe.pendingTags));
  private probeHistoryScope: ClientScope | null = null;
  private projectedProbeScope: ClientScope | null = null;
  private projectedPolicyScope: ClientScope | null = null;
  private probeHistoryRequest = 0;
  private manualProbeObservations = new Map<string, RestoredProbeObservation>();

  // Top floating toast
  toast = $state<MobileToast | null>(null);
  activeImportStageLabel = $state<string | null>(null);
  appVersion = $state<string | null>(null);
  private lastAppConfig: AppConfig | null = null;
  importBusy = $state(false);
  importError = $state<string | null>(null);
  importErrorTitle = $state<string | undefined>();
  importErrorDetail = $state<string | undefined>();
  importRetryable = $state(false);
  private importSeq = 0;
  private importViewEpoch = 0;

  detachImportView() {
    this.importViewEpoch++;
  }
  private toastTimer: number | null = null;
  private demoConnectTimer: number | null = null;
  private toastSeq = 0;
  private probeTimer: VisibilityIntervalController | null = null;
  private probeVisibilityCleanup: (() => void) | null = null;
  private probeTerminalEventCleanup: (() => void) | null = null;
  private probeRunSeq = 0;
  private probeAdmissionPending = $state(false);
  private updatingProfileIds = $state<Record<string, boolean>>({});
  private switchingProfileId = $state<string | null>(null);
  private switchingProxyMode = $state(false);
  private selectingNodeKey = $state<string | null>(null);
  private nodeSelectionSeq = 0;
  private savingIpv6 = $state(false);
  private savingTunBypassLan = $state(false);
  private probeTargetsByGroup = new Map<string, string[]>();
  private systemStatusSeq = 0;
  private uptimeTimer: VisibilityIntervalController | null = null;
  private realConnectedAtMs: number | null = null;
  private demoConnectedAtMs: number | null = null;
  private liveSessionEpoch = 0;
  private platformRequestSeq = 0;
  private lastCommittedPlatformSeq = 0;
  private liveVpnStatusInFlight = false;
  private liveTrafficInFlight = false;
  private bootstrapRequestSeq = 0;
  private lastBootstrapKey: string | null = null;
  private subscriptionsHydrated = false;
  private subscriptionsInFlight = false;
  private subscriptionReadSeq = 0;
  private subscriptionDetailKey?: number;
  private settingsHydrated = false;
  private settingsInFlight = false;
  private rulesInFlight = false;
  private rulesInFlightKey: string | null = null;
  private deferredPostPaintTimer: number | null = null;
  private liveOutboundTrafficInFlight = false;
  private liveConnectionsInFlight = false;
  private liveNodesInFlight = false;
  private liveOutboundTrafficByTag = new Map<string, OutboundTrafficTotal>();
  private liveOutboundTrafficByKey = new Map<string, OutboundTrafficTotal>();
  private realUptimeSec = $state(0);
  private importAttempts = new WeakMap<object, Map<string, {
    id?: string; revision?: number; blocked?: string; detail?: string; active?: string | null; generation?: number; hostGeneration?: number;
  }>>();
  private blockedLocalImports = new Map<string, string>();
  private uncertainImportUrls = new Set<string>();
  private selectedFlatNodeTag = $state<string | null>(null);
  private autoHideTimeoutNodesByProfile = $state<Record<string, boolean>>({});
  private onboardingPreviewMode = $state<ProxyMode | null>(null);
  private lastConfirmedConnected = false;
  private userInitiatedDisconnect = false;
  private localDiagnosticLogs: MobileLogItem[] = [];
  private localDiagnosticLogSeq = 0;

  constructor() {
    if (browser) {
      this.hydratePrefs();
      // Always start in real runtime mode without auto-seeding demo/fake data.
      // When no backend/traffic data exists, pages render honest empty states.
      this.demoMode = false;
      if (hasTauriBackend()) {
        this.lastConfirmedConnected = this.readPersistedConnectedMarker();
      }
    }
    this.lastRuntimeContextFingerprint = this.computeRuntimeContextFingerprint();
    this.runtimeContextTrackingReady = true;
    guiState.subscribeRuntimeMutation(() => {
      this.syncRuntimeContextRevision();
    });
  }

  private hydratePrefs() {
    try {
      const icon = localStorage.getItem(PREF_NODE_ICON_KEY);
      if (icon === 'letter' || icon === 'flag') this.nodeIconStyle = icon;
      const layout = localStorage.getItem(PREF_NODE_LAYOUT_KEY);
      if (layout === 'list' || layout === 'grid') this.nodeLayout = layout;
      const size = localStorage.getItem(PREF_NODE_SIZE_KEY);
      if (size === 'compact' || size === 'standard' || size === 'large') this.nodeSize = size;
      const dog = localStorage.getItem(PREF_CONNECTION_DOG_KEY);
      if (dog === 'yellow' || dog === 'black' || dog === 'brown' || dog === 'crab') this.connectionDogStyle = dog;
      const autoHideRaw = localStorage.getItem(PREF_AUTO_HIDE_TIMEOUT_NODES_KEY);
      if (autoHideRaw) {
        const parsed = JSON.parse(autoHideRaw) as Record<string, unknown>;
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
          const restored: Record<string, boolean> = {};
          for (const [profileId, enabled] of Object.entries(parsed)) {
            if (profileId && enabled === true) restored[profileId] = true;
          }
          this.autoHideTimeoutNodesByProfile = restored;
        }
      }
      if (DEV_DEMO_ALLOWED && !hasTauriBackend()) {
        const raw = localStorage.getItem(DEMO_BYPASS_PREF);
        if (raw) {
          const saved = readAppBypassSelection(JSON.parse(raw));
          this.appBypassMode = saved.mode;
          this.demoBypassPackages = new Set(saved.packages);
        }
      }
    } catch {
      // Ignore storage errors.
    }
  }

  seedDemoData() {
    if (!import.meta.env.DEV) return;
    this.syncEffectiveDns({
      enabled: true,
      config: createRecommendedDnsConfig('fake_ip'),
      dnsHijack: true,
    });
    void import('./demo-data').then((demo) => {
      if (!this.demoMode) return;
      this.demoConnectionCountsFn = demo.getDemoConnectionCounts;
      this.demoConnectionsForModeFn = demo.getDemoConnectionsForMode;
      this.profiles = demo.DEMO_PROFILES.map((p) => ({ ...p }));
      this.nodes = demo.DEMO_NODES.map((n) => ({
        ...n,
        groups: [...n.groups],
        latencyHistory: [...n.latencyHistory],
      }));
      this.groups = demo.DEMO_GROUPS.map((g) => ({ ...g, members: [...g.members] }));
      this.rulesProjection = projectDemoRules(
        demo.DEMO_RULES,
        this.activeProfile?.name ?? demo.DEMO_PROFILES[0]?.name ?? 'get-gate-pro',
      );
      this.rules = this.rulesProjection.rules;
      this.rulesProjectionOwner = { profileId: this.rulesProjection.profileId, revision: null };
      this.rulesLoadState = 'ready';
      this.rulesLoadError = null;
      this.rulesLoadWarning = null;
      this.demoBaseConnections = demo.DEMO_CONNECTIONS.map((c) => ({ ...c }));
      this.connections = demo.getDemoConnectionsForMode(
        this.demoProxyMode,
        this.demoBaseConnections,
      );
      this.demoInitialConnectionCount = demo.DEMO_CONNECTIONS.length;
      this.logs = demo.DEMO_LOGS.map((l) => ({ ...l }));
      this.demoDownSeries = demo.DEMO_SPEED_DOWN.map((v) => v * OVERVIEW_MBPS_TO_BPS);
      this.demoUpSeries = demo.DEMO_SPEED_UP.map((v) => v * OVERVIEW_MBPS_TO_BPS);
      this.bypassApps = demo.DEMO_BYPASS_APPS.map((a) => ({
        ...a,
        excluded: this.demoBypassPackages ? this.demoBypassPackages.has(a.packageName) : a.excluded,
      }));
      this.installedApps = demo.DEMO_BYPASS_APPS.map((a) => ({
        packageName: a.packageName,
        label: a.name,
        isSystem: a.packageName.startsWith('com.android.'),
        iconDataUrl: null,
      }));
      this.installedAppsState = 'loaded';
      this.installedAppsError = null;
      this.selectedBypassPackages = this.bypassApps
        .filter((a) => a.excluded)
        .map((a) => a.packageName);
      if (this.appBypassMode === 'all') this.selectedBypassPackages = [];
      this.activeGroupName = this.groups[0]?.name ?? '自动选择';
    });
  }

  setDemoMode(enabled: boolean) {
    if (!DEV_DEMO_ALLOWED) return;
    this.demoMode = enabled;
    this.inlineStatusHint = null;
    if (browser) {
      try {
        localStorage.setItem(PREF_DEMO_KEY, enabled ? '1' : '0');
      } catch {}
    }
    if (enabled) {
      this.seedDemoData();
      this.showToast('已切换为交互演示数据');
    } else {
      this.profiles = [];
      this.nodes = [];
      this.groups = [];
      this.rules = [];
      this.rulesProjection = createEmptyRulesProjection();
      this.rulesProjectionOwner = null;
      this.rulesLoadState = 'idle';
      this.rulesLoadError = null;
      this.rulesLoadWarning = null;
      this.connections = [];
      this.logs = [];
      this.dnsAppConfig = undefined;
      this.dnsLoadState = 'idle';
      this.dnsLoadError = null;
      this.dnsEffectiveDigest = null;
      void this.refreshAll();
      this.showToast('已切回真实后端数据');
    }
  }

  // ── Derived View State ───────────────────────────────────────────────

  get connectionState(): ConnectionVisualState {
    return resolveMobileConnectionVisualState({
      demoMode: this.demoMode,
      demoConnState: this.demoConnState,
      mobileConnecting: this.mobileConnecting,
      guiIsConnecting: guiState.isConnecting || guiState.isStartingCore || guiState.isStoppingCore,
      guiIsConnected: guiState.isConnected,
      guiProcessRunning: guiState.isProcessRunning,
      guiConnectionState: guiState.connection?.state,
      platform: this.platform,
    });
  }

  get isConnected(): boolean {
    return this.connectionState === 'connected';
  }

  get isConnecting(): boolean {
    return this.connectionState === 'connecting';
  }

  get isBusy(): boolean {
    return this.isConnecting || this.loading;
  }

  get isProbeBusy(): boolean {
    return this.probe.running || this.probeAdmissionPending;
  }

  isUpdatingProfile(profileId?: string | null): boolean {
    if (!profileId) return false;
    return this.updatingProfileIds[profileId] === true;
  }

  get isSwitchingProfile(): boolean {
    return this.switchingProfileId !== null;
  }

  get isSwitchingProxyMode(): boolean {
    return this.switchingProxyMode;
  }

  get isSwitchingSystemProxy(): boolean {
    return guiState.isSwitchingSystemProxy;
  }

  get isSwitchingTun(): boolean {
    return guiState.isSwitchingTun;
  }

  get isSelectingNode(): boolean {
    return this.selectingNodeKey !== null;
  }

  get isSavingIpv6(): boolean {
    return this.savingIpv6;
  }

  get isSavingTunBypassLan(): boolean {
    return this.savingTunBypassLan;
  }

  get uptimeSeconds(): number {
    if (this.demoMode) return this.demoUptimeSec;
    if (!this.isConnected) return 0;
    // Reference realUptimeSec so Svelte re-evaluates on each visible 1s tick and resume sync.
    const tickSec = this.realUptimeSec;
    return resolveMobileUptimeSeconds({
      demoMode: false,
      demoUptimeSec: 0,
      isConnected: true,
      startedAtUnixMs: guiState.connection?.startedAtUnixMs,
      uptimeMs: guiState.connection?.uptimeMs,
      fallbackConnectedAtMs: this.realConnectedAtMs,
      fallbackTickSec: tickSec,
      nowMs: Date.now(),
    });
  }

  get proxyMode(): ProxyMode | null {
    if (!this.demoMode && !this.hasActiveProfile && this.onboardingPreviewMode !== null) {
      return this.onboardingPreviewMode;
    }
    return resolveMobileProxyMode({
      demoMode: this.demoMode,
      demoProxyMode: this.demoProxyMode,
      proxyModeStatus: guiState.proxyMode,
      hasActiveProfile: this.hasActiveProfile,
      isConnected: this.isConnected,
    });
  }

  /**
   * Pure UI preview mode switcher for first-launch onboarding when no profile has
   * been imported yet. Updates SegmentedControl & PowerOrb palette locally without
   * invoking backend setProxyMode or showing any missing-profile error toast.
   */
  setOnboardingPreviewMode(mode: ProxyMode): void {
    if (this.demoMode) {
      this.demoProxyMode = mode;
      return;
    }
    this.onboardingPreviewMode = mode;
  }

  clearOnboardingPreviewMode(): void {
    this.onboardingPreviewMode = null;
  }

  get proxyModeUnconfirmed(): boolean {
    return resolveMobileProxyModeUnconfirmed({
      demoMode: this.demoMode,
      proxyModeStatus: guiState.proxyMode,
      hasActiveProfile: this.hasActiveProfile,
      isConnected: this.isConnected,
    });
  }

  get proxyModeMessage(): string | null {
    if (this.demoMode) return null;
    const raw = guiState.proxyMode?.message?.trim() ?? '';
    if (!raw) return null;
    return normalizeMobileErrorText(raw, '请重新选择或刷新核对');
  }

  get systemProxySupported(): boolean {
    return resolveMobileSystemProxySupported(this.platform, this.demoMode);
  }

  get systemProxyEnabled(): boolean {
    if (this.demoMode) return this.demoSystemProxyEnabled;
    return Boolean(guiState.isSystemProxyEnabled);
  }

  get systemProxyEndpointLabel(): string {
    if (this.demoMode) {
      return `${this.localProxyHost || '127.0.0.1'}:${this.mixedPort || 7890}`;
    }
    const host = (
      guiState.connection?.systemProxyHost ||
      guiState.connection?.localProxyHost ||
      this.localProxyHost ||
      '127.0.0.1'
    ).trim() || '127.0.0.1';
    const port =
      (guiState.connection?.systemProxyPort && guiState.connection.systemProxyPort > 0
        ? guiState.connection.systemProxyPort
        : null) ??
      (guiState.connection?.localProxyPort && guiState.connection.localProxyPort > 0
        ? guiState.connection.localProxyPort
        : null) ??
      (this.mixedPort > 0 ? this.mixedPort : 7890);
    return `${host}:${port}`;
  }

  get systemProxySubtitle(): string {
    if (!this.systemProxySupported) {
      if (this.platform?.platform === 'android' && this.platform.bundledKernelAvailable) {
        return '需 Android 10 及以上';
      }
      return '当前平台不支持系统代理';
    }
    if (this.systemProxyEnabled) {
      return `已开启 · ${this.systemProxyEndpointLabel}`;
    }
    return '未开启';
  }

  get tunEnabled(): boolean {
    if (this.demoMode) return this.demoTunEnabled;
    return Boolean(guiState.tunStatus?.enabled);
  }

  get vpnSupported(): boolean {
    if (this.demoMode) return true;
    return Boolean(this.platform?.vpnSupported);
  }

  get tunSubtitle(): string {
    if (this.platform?.mobile && !this.vpnSupported) {
      return '待内核支持，当前设置暂不生效';
    }
    if (!this.tunEnabled) {
      return '已关闭 · 仅使用本地代理端口';
    }
    if (!this.isConnected) {
      return '已开启 · 连接后接管系统流量';
    }
    return '已开启 · TUN 接管全部流量';
  }

  get activeProfile(): MobileProfileItem | undefined {
    return this.explicitActiveProfile;
  }

  get explicitActiveProfile(): MobileProfileItem | undefined {
    return this.profiles.find((p) => p.active);
  }

  getRulesViewState(routeKey: number) {
    return this.rulesViewStateMap.get(routeKey);
  }

  saveRulesViewState(
    routeKey: number,
    state: {
      activeView: 'groups' | 'routes';
      groupQuery: string;
      routeQuery: string;
      policyFilter: 'all' | 'auto' | 'direct' | 'reject' | 'dns' | 'other';
      visibleRouteCount: number;
      scrollTop: number;
    },
  ) {
    this.rulesViewStateMap.set(routeKey, state);
    if (this.rulesViewStateMap.size > 16) {
      const oldestKey = this.rulesViewStateMap.keys().next().value;
      if (oldestKey !== undefined && oldestKey !== routeKey) {
        this.rulesViewStateMap.delete(oldestKey);
      }
    }
  }

  get currentNode(): MobileNodeItem | undefined {
    const nodeByTag = new Map(this.nodes.map((n) => [n.tag, n]));
    const groupByName = new Map(this.groups.map((g) => [g.name, g]));
    const resolveFromGroup = (
      group: MobilePolicyGroup | undefined,
      visited: Set<string>,
    ): MobileNodeItem | undefined => {
      if (!group || visited.has(group.name)) return undefined;
      visited.add(group.name);
      if (group.selected) {
        const directHit = nodeByTag.get(group.selected);
        if (directHit) return directHit;
        const nested = groupByName.get(group.selected);
        if (nested) {
          const nestedHit = resolveFromGroup(nested, visited);
          if (nestedHit) return nestedHit;
        }
      }
      for (const memberTag of group.members) {
        const hit = nodeByTag.get(memberTag);
        if (hit) return hit;
      }
      for (const memberTag of group.members) {
        const nested = groupByName.get(memberTag);
        if (nested) {
          const nestedHit = resolveFromGroup(nested, visited);
          if (nestedHit) return nestedHit;
        }
      }
      return undefined;
    };
    if (this.groups.length === 0) {
      // A flat inventory is not a runtime selection. In particular, a
      // rule-mode profile without MATCH can have a direct final action.
      if (!this.demoMode) return undefined;
      if (this.selectedFlatNodeTag) {
        const flatHit = nodeByTag.get(this.selectedFlatNodeTag);
        if (flatHit) return flatHit;
      }
      return this.nodes[0];
    }
    const primaryGroup = this.groups.find((g) => g.name === this.activeGroupName) ?? this.groups[0];
    return resolveFromGroup(primaryGroup, new Set()) ?? this.nodes[0];
  }

  // ── Timed-out node visibility ──────────────────────────────────────
  // The switch lives on each subscription profile and is stored locally by
  // profile id. Filtering is display-only: probe target resolution keeps
  // reading the complete `nodes`/`groups` state, so hidden nodes still get
  // probed on every run and reappear as soon as a probe succeeds.

  isAutoHideTimeoutNodesEnabled(profileId?: string | null): boolean {
    if (!profileId) return false;
    return this.autoHideTimeoutNodesByProfile[profileId] === true;
  }

  setAutoHideTimeoutNodes(profileId: string, enabled: boolean): void {
    if (!profileId) return;
    const next = { ...this.autoHideTimeoutNodesByProfile };
    if (enabled) next[profileId] = true;
    else delete next[profileId];
    this.autoHideTimeoutNodesByProfile = next;
    if (!browser) return;
    try {
      if (Object.keys(next).length === 0) {
        localStorage.removeItem(PREF_AUTO_HIDE_TIMEOUT_NODES_KEY);
      } else {
        localStorage.setItem(PREF_AUTO_HIDE_TIMEOUT_NODES_KEY, JSON.stringify(next));
      }
    } catch {
      // Ignore storage errors.
    }
  }

  get autoHideTimeoutNodesActive(): boolean {
    const profile = this.activeProfile;
    if (!profile || profile.kind !== 'subscription') return false;
    return this.isAutoHideTimeoutNodesEnabled(profile.id);
  }

  private collectInUseNodeTags(): Set<string> {
    const nodeTags = new Set(this.nodes.map((node) => node.tag));
    const groupByName = new Map(this.groups.map((group) => [group.name, group]));
    const keep = new Set<string>();
    const resolve = (tag: string | undefined, visited: Set<string>) => {
      if (!tag || visited.has(tag)) return;
      visited.add(tag);
      if (nodeTags.has(tag)) {
        keep.add(tag);
        return;
      }
      const nested = groupByName.get(tag);
      if (nested?.selected) resolve(nested.selected, visited);
    };
    for (const group of this.groups) resolve(group.selected, new Set());
    const current = this.currentNode;
    if (current) keep.add(current.tag);
    if (this.selectedFlatNodeTag && nodeTags.has(this.selectedFlatNodeTag)) {
      keep.add(this.selectedFlatNodeTag);
    }
    return keep;
  }

  /** Node tags hidden by the switch. The current/in-use node is always kept. */
  get timeoutHiddenNodeTags(): Set<string> {
    if (!this.autoHideTimeoutNodesActive) return new Set<string>();
    const keep = this.collectInUseNodeTags();
    const hidden = new Set<string>();
    for (const node of this.nodes) {
      if (!keep.has(node.tag) && isNodeProbeTimedOut(node)) hidden.add(node.tag);
    }
    return hidden;
  }

  get visibleNodes(): MobileNodeItem[] {
    return filterVisibleNodes(this.nodes, {
      autoHideTimeoutNodes: this.autoHideTimeoutNodesActive,
      keepTags: this.collectInUseNodeTags(),
    });
  }

  visibleGroupMemberTags(group: MobilePolicyGroup): string[] {
    return filterGroupMemberTags(group.members, this.timeoutHiddenNodeTags);
  }

  get hasLiveTrafficRate(): boolean {
    if (!this.isConnected) return false;
    if (this.demoMode) return this.demoDownSeries.length > 0 || this.demoUpSeries.length > 0;
    return overviewData.speedHistory.length > 0;
  }

  get downloadBps(): number {
    if (!this.isConnected) return 0;
    if (this.demoMode) return this.demoDownSeries.at(-1) ?? 0;
    return overviewRateMbToBps(overviewData.speedHistory.at(-1)?.down);
  }

  get uploadBps(): number {
    if (!this.isConnected) return 0;
    if (this.demoMode) return this.demoUpSeries.at(-1) ?? 0;
    return overviewRateMbToBps(overviewData.speedHistory.at(-1)?.up);
  }

  get downHistory(): number[] {
    if (!this.isConnected) return Array.from({ length: 60 }, () => 0);
    if (this.demoMode) return this.demoDownSeries;
    return extractMobileSpeedSeries(overviewData.speedHistory, 'down', 60);
  }

  get upHistory(): number[] {
    if (!this.isConnected) return Array.from({ length: 60 }, () => 0);
    if (this.demoMode) return this.demoUpSeries;
    return extractMobileSpeedSeries(overviewData.speedHistory, 'up', 60);
  }

  get sessionDownloadBytes(): number {
    if (this.demoMode) return this.isConnected ? this.demoSessionDownBytes : 0;
    return resolveMobileSessionBytes({
      isMobileRuntime: Boolean(this.platform?.mobile),
      isConnected: this.isConnected,
      captureSessionBytes: overviewData.captureSessionDownBytes,
      totalBytes: overviewData.totalDownBytes,
    });
  }

  get sessionUploadBytes(): number {
    if (this.demoMode) return this.isConnected ? this.demoSessionUpBytes : 0;
    return resolveMobileSessionBytes({
      isMobileRuntime: Boolean(this.platform?.mobile),
      isConnected: this.isConnected,
      captureSessionBytes: overviewData.captureSessionUpBytes,
      totalBytes: overviewData.totalUpBytes,
    });
  }

  get todayDownloadBytes(): number {
    if (this.demoMode) return this.demoTodayDownBytes;
    return overviewData.totalDownBytes;
  }

  get todayUploadBytes(): number {
    if (this.demoMode) return this.demoTodayUpBytes;
    return overviewData.totalUpBytes;
  }

  get activeConnectionCounts(): { total: number; proxy: number; direct: number } {
    if (!this.isConnected) return { total: 0, proxy: 0, direct: 0 };
    if (DEV_DEMO_ALLOWED && this.demoMode) {
      if (this.demoConnectionCountsFn) {
        return this.demoConnectionCountsFn(
          this.demoProxyMode,
          this.connections.length,
          this.demoInitialConnectionCount,
        );
      }
      if (this.connections.length === 0) return { total: 0, proxy: 0, direct: 0 };
      const closed = Math.max(0, this.demoInitialConnectionCount - this.connections.length);
      const baseProxy = this.demoProxyMode === 'global' ? 42 : this.demoProxyMode === 'direct' ? 0 : 28;
      const baseDirect = this.demoProxyMode === 'global' ? 0 : this.demoProxyMode === 'direct' ? 42 : 14;
      const proxy = Math.max(0, baseProxy - Math.min(baseProxy, closed));
      const direct = Math.max(0, baseDirect - Math.max(0, closed - baseProxy));
      return { total: proxy + direct, proxy, direct };
    }
    const direct = this.connections.filter((c) => c.isDirect).length;
    const total = this.connections.length;
    return { total, proxy: Math.max(0, total - direct), direct };
  }

  get ruleCounts(): {
    total: number;
    auto: number;
    direct: number;
    reject: number;
    dns: number;
    other: number;
  } {
    return countProjectedRulesByPolicy(this.rulesProjection.explicitRules, this.groups);
  }

  /** True only when the projected rules belong to the active profile revision. */
  get rulesHydrated(): boolean {
    if (this.demoMode) return this.rulesLoadState === 'ready' && !this.rulesLoadError;
    const activeProfile = this.activeProfile;
    return isMobileRulesProjectionReady({
      loadState: this.rulesLoadState,
      loadError: this.rulesLoadError,
      owner: this.rulesProjectionOwner,
      activeProfileId: activeProfile?.id ?? null,
      activeProfileRevision: activeProfile?.revision ?? null,
      projectionProfileId: this.rulesProjection.profileId,
    });
  }

  get selectedBypassPackageSet(): Set<string> {
    return new Set(this.selectedBypassPackages);
  }

  get selectedBypassCount(): number {
    return this.selectedBypassPackages.length;
  }

  get excludedBypassCount(): number {
    return this.selectedBypassPackages.length;
  }

  get appBypassSummary(): string {
    return formatAppBypassSummary(this.appBypassMode, this.selectedBypassPackages.length);
  }

  get appBypassSubtitle(): string {
    return formatAppBypassSubtitle(this.appBypassMode, this.selectedBypassPackages.length);
  }

  get appBypassCaptureScope(): string {
    return formatAppBypassCaptureScope(this.appBypassMode, this.selectedBypassPackages.length);
  }

  get appBypassRequiresSelection(): boolean {
    return this.appBypassMode === 'proxy' && this.selectedBypassPackages.length === 0;
  }

  get appBypassHasUnappliedChanges(): boolean {
    if (!this.tunEnabled) return false;
    const currentFp = computeAppBypassFingerprint(
      this.appBypassMode,
      this.selectedBypassPackages,
    );
    if (this.appBypassAppliedFingerprint !== null) {
      return this.appBypassAppliedFingerprint !== currentFp;
    }
    return this.appBypassPendingApply;
  }

  get coreVersion(): string {
    return guiState.coreOverview?.version?.trim() || '内核未接入';
  }

  get probeAborted(): boolean {
    return this.probe.aborted;
  }

  get hasActiveProfile(): boolean {
    if (this.demoMode) return this.profiles.length > 0;
    if (this.profileSettingsSnapshot !== null) {
      return this.profileSettingsSnapshot.profileId.trim().length > 0;
    }
    return this.profiles.some((p) => p.active);
  }

  get urlTestLocallyEdited(): boolean {
    if (this.demoMode) return this.demoEditedSections.includes('urlTest');
    return isLocallyEdited(this.profileSettingsSnapshot, 'urlTest');
  }

  get localProxyLocallyEdited(): boolean {
    if (this.demoMode) return this.demoEditedSections.includes('localProxy');
    return isLocallyEdited(this.profileSettingsSnapshot, 'localProxy');
  }

  get tunLocallyEdited(): boolean {
    if (this.demoMode) return this.demoEditedSections.includes('tun');
    return isLocallyEdited(this.profileSettingsSnapshot, 'tun');
  }

  get bypassLocallyEdited(): boolean {
    if (this.demoMode) return this.demoEditedSections.includes('bypass');
    return isLocallyEdited(this.profileSettingsSnapshot, 'bypass');
  }

  get urlTestGroupTolerances(): number[] {
    return this.profileSettingsSnapshot?.groupTolerances ?? [];
  }

  // ── Lifecycle ────────────────────────────────────────────────────────

  private syncUptimeFromClock(nowMs = Date.now()): void {
    if (this.demoMode) {
      if (this.demoConnState === 'connected') {
        if (this.demoConnectedAtMs == null) {
          this.demoConnectedAtMs = nowMs - this.demoUptimeSec * 1000;
        }
        this.demoUptimeSec = Math.max(0, Math.floor((nowMs - this.demoConnectedAtMs) / 1000));
      } else {
        this.demoConnectedAtMs = null;
      }
      return;
    }
    if (this.isConnected) {
      const startedAt = guiState.connection?.startedAtUnixMs;
      if (typeof startedAt === 'number' && Number.isFinite(startedAt) && startedAt > 0) {
        this.realConnectedAtMs = startedAt;
      } else if (this.realConnectedAtMs == null) {
        const uptimeMs = guiState.connection?.uptimeMs;
        this.realConnectedAtMs =
          typeof uptimeMs === 'number' && Number.isFinite(uptimeMs) && uptimeMs > 0
            ? nowMs - uptimeMs
            : nowMs - this.realUptimeSec * 1000;
      }
      this.realUptimeSec = resolveMobileUptimeSeconds({
        demoMode: false,
        demoUptimeSec: 0,
        isConnected: true,
        startedAtUnixMs: startedAt,
        uptimeMs: guiState.connection?.uptimeMs,
        fallbackConnectedAtMs: this.realConnectedAtMs,
        fallbackTickSec: this.realUptimeSec,
        nowMs,
      });
    } else {
      this.realConnectedAtMs = null;
      if (this.realUptimeSec !== 0) {
        this.realUptimeSec = 0;
      }
    }
  }

  start(): () => void {
    markWebLaunchStage('mobile_app_start');
    let stopped = false;
    let unsubscribe: UnlistenFn | undefined;
    if (hasTauriBackend()) {
      void listenConfigurationSources(() => {
        if (!stopped) void this.ensureSubscriptionsLoaded(true);
      }).then(off => {
        if (stopped) off();
        else unsubscribe = off;
      }).catch(() => { /* Resume and detail reads still reconcile the catalog. */ });
      void this.bootstrapFirstScreen();
    } else {
      void this.loadAppVersion();
      void this.refreshAll();
    }
    const onSystemResume = () => {
      if (typeof document !== 'undefined' && document.visibilityState !== 'visible') return;
      this.syncUptimeFromClock();
      void this.refreshMobileSystemStatus();
      if (this.isLiveBackend) {
        if (this.profiles.some(p => p.routingState != null)) void this.ensureSubscriptionsLoaded(true);
        void this.refreshAuthoritativeVpnStatus();
      }
    };
    const onVisibilityChange = () => {
      this.uptimeTimer?.sync();
      if (typeof document === 'undefined' || document.visibilityState === 'visible') {
        onSystemResume();
      }
    };
    this.uptimeTimer = createVisibilityPausedInterval(() => {
      this.syncUptimeFromClock();
    }, 1000);
    if (browser) {
      window.addEventListener('focus', onSystemResume);
      document.addEventListener('visibilitychange', onVisibilityChange);
    }
    return () => {
      stopped = true;
      unsubscribe?.();
      if (browser) {
        window.removeEventListener('focus', onSystemResume);
        document.removeEventListener('visibilitychange', onVisibilityChange);
      }
      if (this.deferredPostPaintTimer != null) {
        window.clearTimeout(this.deferredPostPaintTimer);
        this.deferredPostPaintTimer = null;
      }
      if (this.uptimeTimer != null) {
        this.uptimeTimer.stop();
        this.uptimeTimer = null;
      }
      if (this.probeVisibilityCleanup != null) {
        this.probeVisibilityCleanup();
        this.probeVisibilityCleanup = null;
      }
      if (this.probeTerminalEventCleanup != null) {
        this.probeTerminalEventCleanup();
        this.probeTerminalEventCleanup = null;
      }
      if (this.probeTimer != null) {
        this.probeTimer.stop();
        this.probeTimer = null;
      }
      if (this.toastTimer != null) window.clearTimeout(this.toastTimer);
      if (this.demoConnectTimer != null) window.clearTimeout(this.demoConnectTimer);
    };
  }

  /**
   * Single-IPC atomic cold-start bootstrap (S2).
   *
   * Fetches active profile metadata, nodes/policy groups, revision-matched probe
   * history, and minimal authoritative VPN state in ONE round-trip on the same
   * `(profile_id, config_revision, generation)`, removing the 18-IPC `refreshAll()`
   * barriers and rules projection from the first-screen critical path.
   */
  async bootstrapFirstScreen(): Promise<void> {
    if (this.bootstrapping) return;
    if (this.demoMode) {
      this.initialized = true;
      return;
    }
    const epoch = this.liveSessionEpoch;
    const platformSeq = ++this.platformRequestSeq;
    const bootstrapSeq = ++this.bootstrapRequestSeq;
    const receiptEpoch = this.profileReceiptEpoch;
    this.bootstrapping = true;
    this.loading = true;
    const ipcStartMs = markWebLaunchStage('bootstrap_ipc_start');
    try {
      const snap = await getMobileBootstrapSnapshot('cold_start');
      const ipcEndMs = markWebLaunchStage('bootstrap_ipc_end', {
        revision: snap.revision,
      });
      calibrateWebLaunchTrace(snap.launchTrace, ipcStartMs, ipcEndMs);

      if (epoch !== this.liveSessionEpoch || bootstrapSeq !== this.bootstrapRequestSeq || receiptEpoch !== this.profileReceiptEpoch) {
        return;
      }

      const activeProfileId = snap.activeProfileId ?? null;
      const commitKey = `${activeProfileId ?? ''}:${snap.scope.configRevision ?? ''}:${snap.generation}`;

      // Atomic commit of platform, appConfig, profile summaries, nodes/groups,
      // proxy mode, live runtime status (if already running), and revision-matched
      // probe history in a single synchronous pass.
      this.commitPlatformSnapshot(snap.platform, epoch, platformSeq);
      this.syncFromAppConfig(snap.appConfig);
      this.profiles = snap.profiles;

      guiState.configNodes = snap.configNodes;
      guiState.configPolicyGroups = scopedPolicyGroups(snap.configPolicyGroups, snap.scope);
      guiState.policyGroups = scopedPolicyGroups(snap.runtimePolicyGroups, snap.scope);
      if (snap.proxyMode) {
        guiState.proxyMode = snap.proxyMode;
      }
      if (snap.connectionStatus) {
        guiState.connection = snap.connectionStatus;
      }
      if (snap.tunStatus) {
        guiState.tunStatus = snap.tunStatus;
      }

      if ((snap.probeHistory.scope.profileId ?? null) === activeProfileId) {
        this.probeHistoryScope = snap.probeHistory.scope;
        this.manualProbeObservations = extractLatestProbeObservations(
          snap.probeHistory.observations,
          snap.probeHistory.scope,
        );
      } else {
        this.probeHistoryScope = null;
        this.manualProbeObservations.clear();
      }

      this.rulesRefreshSeq++;
      this.rulesInFlightToken++;
      this.rulesInFlight = false;
      this.rulesInFlightKey = null;
      this.rulesProjection = createEmptyRulesProjection();
      this.rules = [];
      this.rulesProjectionOwner = null;
      this.rulesLoadState = 'idle';
      this.rulesLoadError = null;
      this.rulesLoadWarning = null;
      this.lastBootstrapKey = commitKey;
      this.syncNodesFromGuiState();
      markWebLaunchStage('bootstrap_nodes_projected', { revision: snap.revision });

      this.reconcileConnectionState({
        backendError: this.currentBackendDisconnectError(),
        notifyIfUnexpected: this.activeMobileOpToken === null,
      });

      this.loading = false;
      this.initialized = true;
      this.bootstrapError = null;
      markWebLaunchStage('bootstrap_committed', { revision: snap.revision });

      if (browser && typeof requestAnimationFrame === 'function') {
        requestAnimationFrame(() => {
          markWebLaunchStage('first_frame_raf', { revision: snap.revision });
          this.scheduleDeferredPostPaintHydration();
        });
      } else {
        this.scheduleDeferredPostPaintHydration();
      }
    } catch (error) {
      if (epoch === this.liveSessionEpoch && bootstrapSeq === this.bootstrapRequestSeq) {
        this.bootstrapError = formatMobileErrorMessage(error, '读取启动状态失败');
      }
    } finally {
      this.bootstrapping = false;
      this.loading = false;
      this.initialized = true;
    }
  }

  private scheduleDeferredPostPaintHydration(): void {
    if (this.demoMode || !hasTauriBackend()) return;
    if (this.deferredPostPaintTimer != null) return;
    const runDeferred = () => {
      this.deferredPostPaintTimer = null;
      void this.loadAppVersion();
      void this.ensureSubscriptionsLoaded();
      if (this.explicitActiveProfile && this.rulesLoadState === 'idle' && !this.rulesInFlight && !this.loading) {
        void this.ensureRulesLoaded();
      }
      if (this.isConnected) {
        void guiState.refreshCoreOverview();
        void this.refreshLiveTraffic();
      }
    };
    if (browser) {
      this.deferredPostPaintTimer = window.setTimeout(runDeferred, 120);
    } else {
      runDeferred();
    }
  }

  async ensureSubscriptionsLoaded(force = false): Promise<void> {
    if (this.demoMode || !hasTauriBackend()) return;
    // A startup prefetch may have finished before the detail owner was even
    // created. Deduplicate within a route, not across different detail visits.
    const route = mobileNav.currentRoute;
    const key = route?.page === 'profile-detail' ? route.key : undefined;
    if (!force && (key == null || key === this.subscriptionDetailKey) &&
        (this.subscriptionsHydrated || this.subscriptionsInFlight)) return;
    const seq = ++this.subscriptionReadSeq;
    this.subscriptionDetailKey = key;
    this.subscriptionsInFlight = true;
    const epoch = this.liveSessionEpoch;
    try {
      const configs = await listProxyConfigs();
      if (epoch !== this.liveSessionEpoch || seq !== this.subscriptionReadSeq) return;
      const byId = new Map(configs.map(config => [config.id, config]));
      this.profiles = this.profiles.map(profile => {
        const config = byId.get(profile.id);
        if (!config?.subscription) return profile;
        if (profile.revision != null && config.revision < profile.revision) return profile;
        return { ...profile, ...projectMobileProfile(config, profile.active ? profile.id : null) };
      });
      this.subscriptionsHydrated = true;
      this.reconcilePreview(configs);
    } catch {
      // Keep lightweight profile summaries on transient failure.
    } finally {
      if (seq === this.subscriptionReadSeq) this.subscriptionsInFlight = false;
    }
  }

  async ensureRulesLoaded(force = false): Promise<void> {
    if (this.demoMode) {
      this.rulesLoadState = 'ready';
      return;
    }
    const epoch = this.liveSessionEpoch;
    const activeProfile = this.explicitActiveProfile ?? null;
    const activeProfileId = activeProfile?.id ?? null;
    const activeProfileRevision = activeProfile?.revision ?? null;
    const requestKey = `${epoch}:${activeProfileId ?? ''}:${activeProfileRevision ?? ''}`;
    const hydratedForCurrent = this.rulesLoadState === 'ready'
      && !this.rulesLoadError
      && this.rulesProjectionOwner?.profileId === activeProfileId
      && this.rulesProjectionOwner?.revision === activeProfileRevision
      && this.rulesProjection.profileId === activeProfileId;
    if (!force && (hydratedForCurrent || (this.rulesInFlight && this.rulesInFlightKey === requestKey))) return;
    const inFlightToken = ++this.rulesInFlightToken;
    this.rulesInFlight = true;
    this.rulesInFlightKey = requestKey;
    const rulesReqSeq = ++this.rulesRefreshSeq;
    if (this.rulesLoadState === 'idle') {
      this.rulesLoadState = 'loading';
    }
    const profileCurrent = () => {
      const current = this.explicitActiveProfile ?? null;
      if ((current?.id ?? null) !== activeProfileId) return false;
      return activeProfileRevision == null || (current?.revision ?? null) === activeProfileRevision;
    };
    try {
      const [activeCfgRes, ruleRes, appRes] = await Promise.allSettled([
        activeProfile ? getProxyConfig(activeProfile.id) : Promise.resolve(null),
        Promise.all([listUserRuleSets(), listBuiltinRuleSets()]).then(([user, builtins]) => ({ user, builtins })),
        getAppConfig(),
      ]);
      if (rulesReqSeq !== this.rulesRefreshSeq || epoch !== this.liveSessionEpoch || !profileCurrent()) return;
      if (activeCfgRes.status === 'fulfilled' && appRes.status === 'fulfilled') {
        const activeCfg = activeCfgRes.value;
        const currentRevision = this.explicitActiveProfile?.revision ?? null;
        if (activeProfileId !== appRes.value.activeProxyConfigId) {
          this.rulesLoadState = 'error';
          this.rulesLoadError = '当前配置已切换，请刷新后再查看规则';
          return;
        }
        if (activeCfg && activeProfile && activeProfileId !== activeCfg.id) return;
        if (activeCfg && currentRevision != null && activeCfg.revision !== currentRevision) {
          this.rulesLoadState = 'error';
          this.rulesLoadError = '当前配置已变更，请刷新后再查看规则';
          return;
        }
        if (activeCfg && activeProfile && currentRevision == null && typeof activeCfg.revision === 'number') {
          this.profiles = this.profiles.map(profile =>
            profile.id === activeProfileId && profile.revision == null
              ? { ...profile, revision: activeCfg.revision }
              : profile);
        }
        const resolvedRevision = activeCfg?.revision ?? currentRevision;
        const metadata = ruleRes.status === 'fulfilled'
          ? projectRuleSetMetadata(ruleRes.value.user.ruleSets, ruleRes.value.builtins, appRes.value.userRouteRules ?? [])
          : [];
        const projection = projectActiveProfileRules({
          configs: activeCfg ? [activeCfg] : [],
          activeConfigId: appRes.value.activeProxyConfigId,
          activeProfile,
          ruleSets: metadata,
        });
        this.rulesProjection = projection;
        this.rules = projection.rules;
        this.rulesProjectionOwner = { profileId: activeProfileId, revision: resolvedRevision };
        this.rulesLoadState = 'ready';
        this.rulesLoadError = null;
        this.rulesLoadWarning =
          ruleRes.status === 'rejected'
            ? '部分规则集条目信息未能加载，仅显示配置中的原始标签。'
            : null;
      } else {
        this.rulesProjectionOwner = null;
        this.rulesLoadState = 'error';
        this.rulesLoadError = formatMobileErrorMessage(
          activeCfgRes.status === 'rejected' ? activeCfgRes.reason : appRes.status === 'rejected' ? appRes.reason : null,
          '读取当前配置规则失败，请稍后重试',
        );
        this.rulesLoadWarning = null;
      }
    } finally {
      if (this.rulesInFlightToken === inFlightToken) {
        this.rulesInFlight = false;
        this.rulesInFlightKey = null;
      }
    }
  }

  async ensureSettingsLoaded(force = false): Promise<void> {
    if (this.demoMode || !hasTauriBackend()) return;
    if (!force && (this.settingsHydrated || this.settingsInFlight)) return;
    this.settingsInFlight = true;
    try {
      await Promise.allSettled([
        this.refreshProfileSettings(),
        this.refreshMobileSystemStatus(),
        this.loadAppVersion(),
      ]);
      this.settingsHydrated = true;
    } finally {
      this.settingsInFlight = false;
    }
  }

  async ensureDnsLoaded(): Promise<void> {
    if (this.demoMode || this.dnsLoadState === 'loaded' || this.dnsLoadState === 'loading') return;
    await this.refreshEffectiveDns();
  }

  async refreshMobileSystemStatus(): Promise<void> {
    if (!hasTauriBackend()) return;
    const seq = ++this.systemStatusSeq;
    try {
      const status = await getMobileSystemIntegrationStatus();
      if (seq !== this.systemStatusSeq) return;
      const extStatus = status as typeof status & {
        autoStartBackgroundLaunchRestricted?: boolean;
      };
      this.autoStartSupported = Boolean(status.autoStartSupported);
      this.autoStartBackgroundLaunchRestricted = Boolean(
        extStatus.autoStartBackgroundLaunchRestricted,
      );
      this.autoStartEnabled = Boolean(status.autoStartSupported && status.autoStartEnabled);
      this.batteryOptimizationSupported = Boolean(status.batteryOptimizationSupported);
      this.ignoringBatteryOptimizations = Boolean(
        status.batteryOptimizationSupported && status.ignoringBatteryOptimizations,
      );
      this.oemAutoStartSettingsSupported = Boolean(status.oemAutoStartSettingsSupported);
      this.oemBatterySettingsSupported = Boolean(status.oemBatterySettingsSupported);
      this.oemLabel = typeof status.oemLabel === 'string' && status.oemLabel.trim() ? status.oemLabel.trim() : null;
      const notifPerm = await checkRuntimePermission('notifications');
      if (seq === this.systemStatusSeq) {
        this.notificationPermissionStatus = notifPerm.status;
      }
    } catch {
      // Preserve last known state on transient IPC failure.
    }
  }

  private async loadAppVersion() {
    if (this.appVersion) return;
    try {
      const version = (await mobileAboutGateway.version())?.trim();
      if (version) this.appVersion = version;
    } catch {
      // Ignore outside Tauri host runtime
    }
  }

  private syncFromAppConfig(cfg: AppConfig, epoch = this.profileReceiptEpoch) {
    if (epoch === this.profileReceiptEpoch) this.observeActivation(cfg);
    this.lastAppConfig = cfg;
    this.localProxyHost = cfg.systemProxy?.localProxy?.host?.trim() || DEFAULT_LOCAL_PROXY_HOST;
    this.mixedPort = cfg.systemProxy?.localProxy?.port || DEFAULT_LOCAL_PROXY_PORT;
    this.urlTestUrl = cfg.core.urlTest?.url?.trim() || DEFAULT_URL_TEST_URL;
    this.urlTestToleranceMs =
      typeof cfg.core.urlTest?.toleranceMs === 'number' &&
      Number.isSafeInteger(cfg.core.urlTest.toleranceMs) &&
      cfg.core.urlTest.toleranceMs >= 0
        ? cfg.core.urlTest.toleranceMs
        : DEFAULT_URL_TEST_TOLERANCE_MS;
    this.autoConnectEnabled = Boolean(cfg.startup?.autoConnect);
    this.ipv6Enabled = readEffectiveTunDualStack(cfg);
    this.tunMtu = readEffectiveTunMtu(cfg);
    this.tunSniffEnabled = readEffectiveTunSniff(cfg);
    this.tunSniffOverrideDestination = readEffectiveTunSniffOverrideDestination(cfg);
    const bypass = projectSettings(cfg).settings.bypass;
    this.tunBypassLan = readTunBypassLanFromConfig(bypass);
    this.tunCustomBypassRules = extractCustomBypassRules(bypass);
    if (!this.appBypassSaving) {
      const { mode, packages } = readAppBypassSelection(cfg.systemProxy.tun);
      this.appBypassMode = mode;
      this.selectedBypassPackages = packages;
      if (this.tunEnabled && this.appBypassAppliedFingerprint === null && !this.appBypassPendingApply) {
        this.appBypassAppliedFingerprint = computeAppBypassFingerprint(mode, packages);
      } else if (!this.tunEnabled) {
        this.appBypassAppliedFingerprint = null;
        this.appBypassPendingApply = false;
      }
    }
  }

  private syncFromProfileSettings(snapshot: ProfileSettings | null | undefined) {
    if (!snapshot || typeof snapshot !== 'object' || !snapshot.settings) {
      return;
    }
    const normalizedSnapshot: ProfileSettings = {
      ...snapshot,
      profileId: typeof snapshot.profileId === 'string' ? snapshot.profileId : '',
      editedFields: Array.isArray(snapshot.editedFields) ? snapshot.editedFields : [],
    };
    this.profileSettingsSnapshot = normalizedSnapshot;
    const settings = normalizedSnapshot.settings;
    const rawHost = settings.localProxy?.host?.trim() ?? '';
    this.localProxyHost = normalizeLocalProxyHost(rawHost) ?? (rawHost || DEFAULT_LOCAL_PROXY_HOST);
    this.mixedPort =
      typeof settings.localProxy?.port === 'number' &&
      Number.isInteger(settings.localProxy.port) &&
      settings.localProxy.port >= 1 &&
      settings.localProxy.port <= 65535
        ? settings.localProxy.port
        : DEFAULT_LOCAL_PROXY_PORT;
    this.urlTestUrl = settings.urlTest?.url?.trim() || DEFAULT_URL_TEST_URL;
    this.urlTestToleranceMs =
      typeof settings.urlTest?.toleranceMs === 'number' &&
      Number.isSafeInteger(settings.urlTest.toleranceMs) &&
      settings.urlTest.toleranceMs >= 0
        ? settings.urlTest.toleranceMs
        : DEFAULT_URL_TEST_TOLERANCE_MS;
    if (typeof settings.tun?.dualStack === 'boolean') {
      this.ipv6Enabled = settings.tun.dualStack;
    }
    if (typeof settings.tun?.sniff === 'boolean') {
      this.tunSniffEnabled = settings.tun.sniff;
    }
    if (typeof settings.tun?.sniffOverrideDestination === 'boolean') {
      this.tunSniffOverrideDestination = settings.tun.sniffOverrideDestination;
    }
    this.tunMtu =
      typeof settings.tun?.mtu === 'number' && Number.isInteger(settings.tun.mtu) && settings.tun.mtu > 0
        ? settings.tun.mtu
        : DEFAULT_TUN_MTU;
    this.tunBypassLan = readTunBypassLanFromConfig(settings.bypass);
    this.tunCustomBypassRules = extractCustomBypassRules(settings.bypass);
  }

  get dnsEffectiveSnapshot(): { dns: AppDnsConfig; digest: string } | null {
    if (this.dnsLoadState !== 'loaded' || !this.dnsAppConfig || !this.dnsEffectiveDigest) {
      return null;
    }
    return {
      dns: JSON.parse(JSON.stringify(this.dnsAppConfig)) as AppDnsConfig,
      digest: this.dnsEffectiveDigest,
    };
  }

  async refreshEffectiveDns(): Promise<{ dns: AppDnsConfig; digest: string } | null> {
    if (this.demoMode) {
      if (!this.dnsAppConfig) {
        this.syncEffectiveDns({
          enabled: true,
          config: createRecommendedDnsConfig('fake_ip'),
          dnsHijack: true,
        });
      }
      return this.dnsEffectiveSnapshot;
    }
    this.dnsLoadState = 'loading';
    this.dnsLoadError = null;
    try {
      const { dns, digest } = await loadMobileDnsEditSnapshot();
      this.syncEffectiveDns(dns, digest);
      return this.dnsEffectiveSnapshot;
    } catch (err) {
      this.dnsLoadState = 'error';
      this.dnsLoadError = formatMobileErrorMessage(err, '读取当前有效 DNS 配置失败，请重新加载后再试');
      this.dnsEffectiveDigest = null;
      return null;
    }
  }

  async refreshProfileSettings(): Promise<ProfileSettings | null> {
    if (this.demoMode) return null;
    try {
      const snapshot = await getProfileSettings();
      this.syncFromProfileSettings(snapshot);
      return snapshot;
    } catch {
      return this.profileSettingsSnapshot;
    }
  }

  async loadAuthoritativeProfileSettings(): Promise<
    { ok: true; snapshot: ProfileSettings | null } | { ok: false; error: string }
  > {
    if (this.demoMode || !hasTauriBackend()) {
      return { ok: true, snapshot: this.profileSettingsSnapshot };
    }
    try {
      const snapshot = await getProfileSettings();
      this.syncFromProfileSettings(snapshot);
      return { ok: true, snapshot };
    } catch (err) {
      return { ok: false, error: formatMobileErrorMessage(err, '读取设置失败，请重试') };
    }
  }

  async refreshAll() {
    if (this.demoMode) {
      this.initialized = true;
      return;
    }
    const epoch = this.liveSessionEpoch;
    const readSeq = ++this.profileListSeq;
    const profileEpoch = this.profileReceiptEpoch;
    const platformSeq = ++this.platformRequestSeq;
    const rulesReqSeq = ++this.rulesRefreshSeq;
    this.loading = true;
    if (this.rulesLoadState === 'idle') {
      this.rulesLoadState = 'loading';
    }
    try {
      const [
        platRes,
        cfgRes,
        clientSettingsRes,
        profileSettingsRes,
        profRes,
        ruleRes,
        connRes,
        logRes,
      ] = await Promise.allSettled([
        getMobilePlatformSnapshot(),
        getAppConfig(),
        loadMobileDnsEditSnapshot(),
        getProfileSettings(),
        listProxyConfigs(),
        Promise.all([listUserRuleSets(), listBuiltinRuleSets()]).then(([user, builtins]) => ({ user, builtins })),
        getGuiConnections({ limit: 200 }),
        getLogs({ limit: 60 }),
        guiState.refreshConfigNodes(),
        this.refreshMobileConfigGroups(),
        this.refreshMobileSystemStatus(),
      ]);

      if (platRes.status === 'fulfilled') {
        this.commitPlatformSnapshot(platRes.value, epoch, platformSeq);
      }
      if (this.platform?.mobile && this.platform.vpnSupported && hasTauriBackend()) {
        await Promise.allSettled([
          guiState.refreshCoreOverview(),
          guiState.refreshConnectionStatus(),
          guiState.refreshTunStatus(),
          guiState.refreshPolicyGroups(),
          guiState.refreshProxyMode(),
          guiState.refreshSelfTest(),
        ]);
        if (this.isConnected) {
          await this.refreshLiveTraffic();
        }
      }
      const profilesCurrent = readSeq === this.profileListSeq && profileEpoch === this.profileReceiptEpoch && epoch === this.liveSessionEpoch;
      if (profilesCurrent && cfgRes.status === 'fulfilled') {
        this.syncFromAppConfig(cfgRes.value);
      }
      if (profileSettingsRes.status === 'fulfilled') {
        this.syncFromProfileSettings(profileSettingsRes.value);
      }
      if (clientSettingsRes.status === 'fulfilled') {
        this.syncEffectiveDns(clientSettingsRes.value.dns, clientSettingsRes.value.digest);
      } else {
        this.dnsLoadState = 'error';
        this.dnsLoadError = formatMobileErrorMessage(
          clientSettingsRes.reason,
          '读取当前有效 DNS 配置失败，请重新加载后再试',
        );
        this.dnsEffectiveDigest = null;
      }

      // A newer per-ID receipt owns both the selection and the profile revision.
      if (profilesCurrent && profRes.status === 'fulfilled' && cfgRes.status === 'fulfilled') {
        this.profiles = profRes.value.filter(cfg => cfg.content != null || cfg.managedSource || cfg.subscription)
          .map(cfg => projectMobileProfile(cfg, cfgRes.value.activeProxyConfigId));
        this.reconcilePreview(profRes.value);
        if (rulesReqSeq === this.rulesRefreshSeq && epoch === this.liveSessionEpoch) {
          const metadata = ruleRes.status === 'fulfilled'
            ? projectRuleSetMetadata(ruleRes.value.user.ruleSets, ruleRes.value.builtins, cfgRes.value.userRouteRules ?? [])
            : [];
          const projection = projectActiveProfileRules({
            configs: profRes.value,
            activeConfigId: cfgRes.value.activeProxyConfigId,
            activeProfile: this.explicitActiveProfile ?? null,
            ruleSets: metadata,
          });
          this.rulesProjection = projection;
          this.rules = projection.rules;
          const activeProfile = this.explicitActiveProfile;
          this.rulesProjectionOwner = {
            profileId: activeProfile?.id ?? null,
            revision: activeProfile?.revision ?? null,
          };
          this.rulesLoadState = 'ready';
          this.rulesLoadError = null;
          this.rulesLoadWarning = ruleRes.status === 'rejected'
            ? '部分规则集条目信息未能加载，仅显示配置中的原始标签。' : null;
        }
      } else if (profilesCurrent) {
        this.rulesProjectionOwner = null;
        this.rulesLoadState = 'error';
        this.rulesLoadError = formatMobileErrorMessage(
          profRes.status === 'rejected' ? profRes.reason : cfgRes.status === 'rejected' ? cfgRes.reason : null,
          '读取当前配置规则失败，请稍后重试',
        );
        this.rulesLoadWarning = null;
      }

      if (!profilesCurrent) return;

      // Cold-start backfill: hydrate latest persisted probe observations for the active profile
      // before projecting nodes & policy groups so latencies restore immediately without showing `—`.
      await this.ensureProbeHistoryHydrated(this.activeProfile?.id ?? null);

      // Sync nodes & groups from guiState
      this.syncNodesFromGuiState();

      if (connRes.status === 'fulfilled') {
        if (
          shouldApplyLiveSessionUpdate({
            capturedEpoch: epoch,
            currentEpoch: this.liveSessionEpoch,
            isConnected: this.isConnected,
          })
        ) {
          this.connections = this.mapGuiConnections(connRes.value.items);
        } else if (!this.isConnected) {
          this.connections = [];
        }
      }

      if (logRes.status === 'fulfilled') {
        this.logs = this.mergeDiagnosticLogs(this.mapLogEntries(logRes.value.items));
      }
      if (hasTauriBackend() && epoch === this.liveSessionEpoch) {
        this.reconcileConnectionState({
          backendError: this.currentBackendDisconnectError(),
          notifyIfUnexpected: this.activeMobileOpToken === null,
        });
      }
    } finally {
      if (readSeq === this.profileListSeq) this.loading = false;
      this.initialized = true;
    }
  }

  private mapGuiConnections(items: GuiConnectionItem[]): MobileConnectionItem[] {
    const nowMs = Date.now();
    const { rates, nextSamples } = deriveSampledConnectionRates(
      items,
      this.prevConnectionSamples,
      nowMs,
    );
    this.prevConnectionSamples = nextSamples;

    return items.map((item) => {
      const dest = item.targetHost || item.destination || '未知目标';
      const port =
        typeof item.targetPort === 'number' && Number.isFinite(item.targetPort) && item.targetPort > 0
          ? item.targetPort
          : undefined;
      const net = (item.network || 'tcp').toUpperCase();
      const protocol: 'TCP' | 'UDP' | 'DNS' =
        port === 53 ? 'DNS' : net === 'UDP' ? 'UDP' : 'TCP';
      const outbound = item.outboundTag || '直连';
      const isDirect = outbound.toLowerCase() === 'direct' || outbound === '直连';
      const processName =
        typeof item.processName === 'string' && item.processName.trim().length > 0
          ? item.processName.trim()
          : undefined;
      const processPath =
        typeof item.processPath === 'string' && item.processPath.trim().length > 0
          ? item.processPath.trim()
          : undefined;
      const relayChain = Array.isArray(item.relayChain)
        ? item.relayChain.map((entry) => entry.trim()).filter(Boolean)
        : [];
      const selectionChain = Array.isArray(item.selectionChain)
        ? item.selectionChain.map((entry) => entry.trim()).filter(Boolean)
        : [];
      const startedAtUnixMs =
        typeof item.startedAtUnixMs === 'number' &&
        Number.isFinite(item.startedAtUnixMs) &&
        item.startedAtUnixMs > 0
          ? item.startedAtUnixMs
          : undefined;
      const durationMs =
        typeof item.durationMs === 'number' && Number.isFinite(item.durationMs) && item.durationMs >= 0
          ? item.durationMs
          : startedAtUnixMs !== undefined
            ? Math.max(0, nowMs - startedAtUnixMs)
            : 0;
      const sampledRate = rates.get(item.flowId);
      return {
        flowId: item.flowId,
        host: dest,
        port,
        protocol,
        matchedRule: item.matchedRule || item.routeAction || '默认规则',
        outboundNode: isDirect ? '直连' : outbound,
        outboundGroup: item.policyTag || (isDirect ? '直连' : '自动选择'),
        isDirect,
        durationSec: Math.max(0, Math.round(durationMs / 1000)),
        downloadBytes: item.bytesDown ?? 0,
        uploadBytes: item.bytesUp ?? 0,
        sourceMac: item.sourceMac,
        processUid: item.processUid,
        processName,
        processPath,
        relayChain: relayChain.length > 0 ? relayChain : undefined,
        selectionChain: selectionChain.length > 0 ? selectionChain : undefined,
        throughputDownBps: sampledRate?.downBps,
        throughputUpBps: sampledRate?.upBps,
        startedAtUnixMs,
      };
    });
  }

  private mapLogEntries(
    items: Awaited<ReturnType<typeof getLogs>>['items'],
  ): MobileLogItem[] {
    return items.slice(0, 50).map((entry) => {
      const lvl = entry.level.toLowerCase();
      const level: 'error' | 'warn' | 'info' =
        lvl.includes('err') ? 'error' : lvl.includes('warn') ? 'warn' : 'info';
      return {
        id: String(entry.id),
        level,
        title:
          entry.source === 'core'
            ? '内核事件'
            : entry.source === 'plugin'
              ? '扩展事件'
              : level === 'error'
                ? '运行错误'
                : level === 'warn'
                  ? '运行警告'
                  : '系统事件',
        summary: formatMobileLogSummary(entry.message, entry.fields),
        timeLabel: formatRelativeTime(entry.occurredAtUnixMs),
        timestampMs: entry.occurredAtUnixMs,
      };
    });
  }

  private bumpLiveSessionEpoch(): number {
    this.liveSessionEpoch += 1;
    return this.liveSessionEpoch;
  }

  private commitPlatformSnapshot(
    snapshot: MobilePlatformSnapshot,
    expectedEpoch: number,
    requestSeq: number,
  ): boolean {
    const result = commitPlatformSnapshot(
      {
        currentEpoch: this.liveSessionEpoch,
        lastCommittedSeq: this.lastCommittedPlatformSeq,
        platform: this.platform,
      },
      snapshot,
      expectedEpoch,
      requestSeq,
    );
    if (!result.committed) return false;
    this.platform = result.platform;
    this.lastCommittedPlatformSeq = result.lastCommittedSeq;
    return true;
  }

  private readPersistedConnectedMarker(): boolean {
    if (!browser) return false;
    try {
      return localStorage.getItem(UNEXPECTED_DISCONNECT_STORAGE_KEY) === '1';
    } catch {
      return false;
    }
  }

  private writePersistedConnectedMarker(connected: boolean): void {
    if (!browser) return;
    try {
      if (connected) {
        localStorage.setItem(UNEXPECTED_DISCONNECT_STORAGE_KEY, '1');
      } else {
        localStorage.removeItem(UNEXPECTED_DISCONNECT_STORAGE_KEY);
      }
    } catch {
      // Ignore storage quota / private mode failures.
    }
  }

  private currentBackendDisconnectError(): string | null {
    const candidates = [
      guiState.connection?.processExitReason,
      this.platform?.reason,
      guiState.connectionError,
    ];
    for (const item of candidates) {
      if (typeof item === 'string' && item.trim().length > 0) {
        return item.trim();
      }
    }
    return null;
  }

  private mergeDiagnosticLogs(remoteLogs: MobileLogItem[]): MobileLogItem[] {
    if (this.localDiagnosticLogs.length === 0) return remoteLogs;
    return [...this.localDiagnosticLogs, ...remoteLogs]
      .sort((a, b) => b.timestampMs - a.timestampMs)
      .slice(0, 50);
  }

  private recordUnexpectedDisconnectLog(summary: string): void {
    const nowMs = Date.now();
    const entry: MobileLogItem = {
      id: `local-unexpected-disconnect-${++this.localDiagnosticLogSeq}-${nowMs}`,
      level: 'warn',
      title: '连接异常中断',
      summary,
      timeLabel: formatRelativeTime(nowMs),
      timestampMs: nowMs,
    };
    this.localDiagnosticLogs = [entry, ...this.localDiagnosticLogs].slice(0, 10);
    this.logs = this.mergeDiagnosticLogs(
      this.logs.filter((item) => !item.id.startsWith('local-unexpected-disconnect-')),
    );
  }

  private reconcileConnectionState(options?: {
    backendError?: string | null;
    notifyIfUnexpected?: boolean;
  }): boolean {
    if (this.demoMode) return false;
    const transition = evaluateUnexpectedDisconnectTransition({
      wasConfirmedConnected: this.lastConfirmedConnected,
      isNowConnected: this.isConnected,
      isNowConnecting: this.isConnecting,
      userInitiatedDisconnect: this.userInitiatedDisconnect,
      activeOpKind: this.activeMobileOpKind,
      captureChangePending: guiState.isSwitchingSystemProxy || guiState.isSwitchingTun,
      backendError: options?.backendError ?? null,
    });
    this.lastConfirmedConnected = transition.nextConfirmedConnected;
    this.userInitiatedDisconnect = transition.nextUserInitiatedDisconnect;
    this.writePersistedConnectedMarker(transition.nextConfirmedConnected);
    if (this.isConnected) {
      this.inlineStatusHint = null;
      return false;
    }
    if (transition.unexpected && transition.message && options?.notifyIfUnexpected !== false) {
      this.resetLiveSessionTelemetry();
      this.lastActionError = transition.message;
      this.inlineStatusHint = transition.message;
      this.recordUnexpectedDisconnectLog(transition.message);
      this.showToast(transition.message, { tone: 'error', durationMs: 5200 });
      return true;
    }
    return false;
  }

  /**
   * Refresh authoritative platform + connection status (e.g. on foreground
   * resume or low-frequency connected poll) so system VPN revocation (`onRevoke`)
   * or unexpected kernel/background process stops immediately exit `connected`,
   * halt uptime, clear stale live telemetry, and alert the user.
   */
  async refreshAuthoritativeVpnStatus(): Promise<void> {
    if (this.demoMode || !hasTauriBackend()) return;
    if (this.liveVpnStatusInFlight) return;
    const wasConnected = this.isConnected;
    const epoch = this.liveSessionEpoch;
    const platformSeq = ++this.platformRequestSeq;
    this.liveVpnStatusInFlight = true;
    try {
      const [platRes] = await Promise.allSettled([
        getMobilePlatformSnapshot(),
        guiState.refreshCoreOverview(),
        guiState.refreshConnectionStatus(),
        guiState.refreshTunStatus(),
      ]);
      if (platRes.status === 'fulfilled') {
        if (!this.commitPlatformSnapshot(platRes.value, epoch, platformSeq)) {
          return;
        }
      } else if (epoch !== this.liveSessionEpoch) {
        return;
      }
      this.syncRuntimeContextRevision();
      const unexpected = this.reconcileConnectionState({
        backendError: this.currentBackendDisconnectError(),
        notifyIfUnexpected: this.activeMobileOpToken === null,
      });
      if (!unexpected && wasConnected && !this.isConnected) {
        this.resetLiveSessionTelemetry();
      }
    } finally {
      this.liveVpnStatusInFlight = false;
    }
  }

  private lookupLiveOutboundTraffic(tag: string): OutboundTrafficTotal | undefined {
    return (
      this.liveOutboundTrafficByTag.get(tag) ??
      this.liveOutboundTrafficByKey.get(normalizeTrafficNodeKey(tag))
    );
  }

  private applyLiveOutboundTrafficToNodes(): void {
    if (this.nodes.length === 0) return;
    let changed = false;
    const nextNodes = this.nodes.map((node) => {
      const live = this.lookupLiveOutboundTraffic(node.tag);
      const nextDown = live?.downloadBytes ?? 0;
      const nextUp = live?.uploadBytes ?? 0;
      if (node.todayDownloadBytes === nextDown && node.todayUploadBytes === nextUp) {
        return node;
      }
      changed = true;
      return {
        ...node,
        todayDownloadBytes: nextDown,
        todayUploadBytes: nextUp,
      };
    });
    if (changed) {
      this.nodes = nextNodes;
    }
  }

  async refreshLiveOutboundTraffic(): Promise<void> {
    if (this.demoMode || !hasTauriBackend() || !this.isConnected) return;
    if (this.liveOutboundTrafficInFlight) return;
    const epoch = this.liveSessionEpoch;
    this.liveOutboundTrafficInFlight = true;
    try {
      const collectedScopes = [];
      let offset = 0;
      const pageSize = 128;
      for (let pageIdx = 0; pageIdx < 8; pageIdx += 1) {
        const res = await trafficGateway.page({ offset, limit: pageSize });
        if (res.scopes.length > 0) {
          collectedScopes.push(...res.scopes);
        }
        if (res.next_offset == null || res.next_offset <= offset || res.scopes.length === 0) {
          break;
        }
        offset = res.next_offset;
      }
      if (
        !shouldApplyLiveSessionUpdate({
          capturedEpoch: epoch,
          currentEpoch: this.liveSessionEpoch,
          isConnected: this.isConnected,
        })
      ) {
        return;
      }
      const extracted = extractOutboundTrafficTotals(collectedScopes);
      const nextByTag = new Map<string, OutboundTrafficTotal>();
      const nextByKey = new Map<string, OutboundTrafficTotal>();
      for (const [tag, totals] of Object.entries(extracted)) {
        nextByTag.set(tag, totals);
        const key = normalizeTrafficNodeKey(tag);
        const existing = nextByKey.get(key);
        if (existing) {
          nextByKey.set(key, {
            downloadBytes: existing.downloadBytes + totals.downloadBytes,
            uploadBytes: existing.uploadBytes + totals.uploadBytes,
          });
        } else {
          nextByKey.set(key, totals);
        }
      }
      this.liveOutboundTrafficByTag = nextByTag;
      this.liveOutboundTrafficByKey = nextByKey;
      this.applyLiveOutboundTrafficToNodes();
    } catch {
      // Gracefully keep current/empty node traffic when kernel does not expose
      // traffic_observation_v1 outbound scopes or on transient IPC error.
    } finally {
      this.liveOutboundTrafficInFlight = false;
    }
  }

  async refreshLiveTraffic(): Promise<void> {
    if (this.demoMode || !hasTauriBackend() || !this.isConnected) return;
    const routePage = mobileNav.currentRoute?.page;
    if (
      routePage === 'traffic-stats' ||
      routePage === 'traffic-detail' ||
      routePage === 'traffic-requests'
    ) {
      void this.refreshLiveOutboundTraffic();
    }
    if (this.liveTrafficInFlight) return;
    const epoch = this.liveSessionEpoch;
    this.liveTrafficInFlight = true;
    try {
      const stats = await getGuiTrafficStats();
      if (
        !shouldApplyLiveSessionUpdate({
          capturedEpoch: epoch,
          currentEpoch: this.liveSessionEpoch,
          isConnected: this.isConnected,
        })
      ) {
        return;
      }
      if (!overviewData.captureSessionActive) {
        overviewData.beginCaptureSession();
      }
      overviewData.applyTrafficRateSample({
        uploadBytesPerSec: stats.uploadBytesPerSec,
        downloadBytesPerSec: stats.downloadBytesPerSec,
        totalUploadBytes: stats.totalUploadBytes,
        totalDownloadBytes: stats.totalDownloadBytes,
        connectionCount: stats.connectionCount,
        sampledAtUnixMs: Date.now(),
        stable: stats.stable ?? true,
      });
    } catch {
      // Preserve last known traffic sample on transient IPC failure.
    } finally {
      this.liveTrafficInFlight = false;
    }
  }

  async refreshLiveConnections(): Promise<void> {
    if (this.demoMode || !this.isConnected) return;
    if (this.liveConnectionsInFlight) return;
    const epoch = this.liveSessionEpoch;
    this.liveConnectionsInFlight = true;
    try {
      const res = await getGuiConnections({ limit: 200 });
      if (
        !shouldApplyLiveSessionUpdate({
          capturedEpoch: epoch,
          currentEpoch: this.liveSessionEpoch,
          isConnected: this.isConnected,
        })
      ) {
        return;
      }
      this.connections = this.mapGuiConnections(res.items);
    } catch {
      // Preserve last known connection snapshot on transient IPC failure.
    } finally {
      this.liveConnectionsInFlight = false;
    }
  }

  async refreshLiveNodes(): Promise<void> {
    if (this.demoMode || !hasTauriBackend() || !this.isConnected) return;
    if (this.liveNodesInFlight) return;
    const epoch = this.liveSessionEpoch;
    this.liveNodesInFlight = true;
    try {
      await Promise.allSettled([
        guiState.refreshPolicyGroups(),
        guiState.refreshProxyMode(),
      ]);
      if (
        !shouldApplyLiveSessionUpdate({
          capturedEpoch: epoch,
          currentEpoch: this.liveSessionEpoch,
          isConnected: this.isConnected,
        })
      ) {
        return;
      }
      this.syncNodesFromGuiState();
    } finally {
      this.liveNodesInFlight = false;
    }
  }

  resetLiveSessionTelemetry(): void {
    if (this.demoMode) return;
    this.bumpLiveSessionEpoch();
    this.connections = [];
    this.prevConnectionSamples.clear();
    this.liveOutboundTrafficByTag.clear();
    this.liveOutboundTrafficByKey.clear();
    this.applyLiveOutboundTrafficToNodes();
    this.realConnectedAtMs = null;
    this.realUptimeSec = 0;
    if (overviewData.captureSessionActive) {
      overviewData.endCaptureSession();
    }
  }

  async syncLogsFromGuiState(): Promise<void> {
    if (this.demoMode) return;
    try {
      const res = await getLogs({ limit: 60 });
      this.logs = this.mergeDiagnosticLogs(this.mapLogEntries(res.items));
    } catch {
      // Preserve last known logs on transient IPC failure.
    }
  }

  private async refreshMobileConfigGroups() {
    // Static rows have no scope. Fence this exact read, including A → B → A changes.
    const before = await getClientCoreSnapshot().catch(() => null);
    const groups = await guiState.refreshConfigPolicyGroups();
    if (!groups?.length || !before?.scope?.profileId || before.scopeGeneration == null ||
        !Number.isSafeInteger(before.scopeGeneration) || before.scopeGeneration < 0) return;
    const after = await getClientCoreSnapshot().catch(() => null);
    if (groups === guiState.configPolicyGroups && after && before.scopeGeneration === after.scopeGeneration
        && samePolicyScope(before.scope, after.scope)) {
      guiState.configPolicyGroups = scopedPolicyGroups(groups, before.scope);
    }
  }

  private async ensureProbeHistoryHydrated(profileId: string | null): Promise<void> {
    if (this.demoMode || !hasTauriBackend()) return;
    if (this.isProbeBusy && this.probeHistoryScope && this.probeHistoryScope.profileId !== profileId) {
      this.stopNodeProbe(false, true);
    }
    const seq = ++this.probeHistoryRequest;
    try {
      const history = await getProbeHistory();
      if (seq !== this.probeHistoryRequest || (this.activeProfile?.id ?? null) !== profileId) return;
      if ((history.scope.profileId ?? null) !== profileId) throw new Error('Probe history scope changed');
      if (this.isProbeBusy && !sameProbeConfiguration(history.scope, this.probeHistoryScope)) {
        this.stopNodeProbe(false, true);
      }
      this.probeHistoryScope = history.scope;
      this.manualProbeObservations = extractLatestProbeObservations(history.observations, history.scope);
    } catch {
      // Do not project results against a configuration whose identity is unconfirmed.
      if (seq === this.probeHistoryRequest) {
        this.probeHistoryScope = null;
        this.manualProbeObservations.clear();
      }
    }
  }

  syncNodesFromGuiState() {
    if (this.demoMode) return;
    const projectionStarted = performance.now();
    const activeProfileId = this.activeProfile?.id ?? null;
    if ((this.probeHistoryScope?.profileId ?? null) !== activeProfileId) {
      this.probeHistoryScope = null;
      this.manualProbeObservations.clear();
    }
    const sameConfiguration = sameProbeConfiguration(this.projectedProbeScope, this.probeHistoryScope);
    this.projectedProbeScope = this.probeHistoryScope;
    const livePolicyGroups = Array.isArray(guiState.policyGroups) ? guiState.policyGroups : [];
    const configPolicyGroups = Array.isArray(guiState.configPolicyGroups) ? guiState.configPolicyGroups : [];
    const configNodes = Array.isArray(guiState.configNodes) ? guiState.configNodes : [];
    const activeScope = activeProfileId && this.probeHistoryScope?.profileId === activeProfileId
      ? this.probeHistoryScope
      : null;
    const policyProjection = resolveMobilePolicyGroupProjection({
      activeProfileId,
      activeScope,
      runtimeGroupsError: Boolean(guiState.policyGroupsError),
      livePolicyGroups,
      configPolicyGroups,
    });
    const rawGroups = policyProjection.groups;
    this.projectedPolicyScope = policyProjection.scope;
    const rawGroupSkeletons = rawGroups.map((g) => ({
      name: g.name,
      members: g.outbounds.map((m) => m.tag),
    }));
    const groupNameSet = new Set(rawGroups.map((g) => g.name));
    const previousGroupByName = new Map(sameConfiguration ? this.groups.map((g) => [g.name, g]) : []);
    const previousByTag = new Map(sameConfiguration ? this.nodes.map((n) => [n.tag, n]) : []);
    const nodeMap = new Map<string, MobileNodeItem>();

    for (const cfgNode of configNodes) {
      if (cfgNode.isSelector) continue;
      if (groupNameSet.has(cfgNode.tag)) continue;
      if (isNonProxyOutbound(cfgNode.tag, cfgNode.protocol)) continue;
      const prev = previousByTag.get(cfgNode.tag);
      const liveTraffic = this.lookupLiveOutboundTraffic(cfgNode.tag);
      const manual = this.manualProbeObservations.get(cfgNode.tag);
      nodeMap.set(cfgNode.tag, {
        id: cfgNode.tag,
        tag: cfgNode.tag,
        protocol: cfgNode.protocol || 'VLESS',
        transport: (cfgNode.network || 'TCP').toUpperCase(),
        security: cfgNode.tls ? 'TLS' : '',
        delayMs: manual ? manual.delayMs : (prev?.delayMs ?? null),
        alive: manual ? manual.alive : (prev?.alive ?? true),
        probeErrorKind: manual ? manual.probeErrorKind : (prev?.probeErrorKind ?? null),
        groups: [],
        sessionUploadBytes: prev?.sessionUploadBytes ?? 0,
        sessionDownloadBytes: prev?.sessionDownloadBytes ?? 0,
        todayUploadBytes: liveTraffic?.uploadBytes ?? prev?.todayUploadBytes ?? 0,
        todayDownloadBytes: liveTraffic?.downloadBytes ?? prev?.todayDownloadBytes ?? 0,
        latencyHistory:
          prev && prev.latencyHistory.length > 0
            ? [...prev.latencyHistory]
            : manual && manual.delayMs > 0
              ? [manual.delayMs]
              : [],
      });
    }

    this.groups = rawGroups.map((g) => {
      const kind = mobileGroupKind(g.kind ?? '');
      const members: string[] = [];
      for (const m of g.outbounds) {
        members.push(m.tag);
        if (groupNameSet.has(m.tag) || isNonProxyOutbound(m.tag, m.type)) {
          continue;
        }
        const manual = this.manualProbeObservations.get(m.tag);
        const existing = nodeMap.get(m.tag);
        if (existing) {
          if (!existing.groups.includes(g.name)) existing.groups.push(g.name);
          if (!manual) {
            if (typeof m.delayMs === 'number') {
              existing.delayMs = m.delayMs;
              existing.probeErrorKind = m.delayMs < 0 ? (existing.probeErrorKind ?? 'timeout') : null;
            }
            if (typeof m.alive === 'boolean') {
              existing.alive = m.alive;
              if (m.alive) existing.probeErrorKind = null;
            }
          }
        } else {
          const prev = previousByTag.get(m.tag);
          const liveTraffic = this.lookupLiveOutboundTraffic(m.tag);
          nodeMap.set(m.tag, {
            id: m.tag,
            tag: m.tag,
            protocol: m.type || 'VLESS',
            transport: 'TCP',
            security: 'TLS',
            delayMs: manual ? manual.delayMs : (m.delayMs ?? prev?.delayMs ?? null),
            alive: manual ? manual.alive : (m.alive ?? prev?.alive ?? true),
            probeErrorKind: manual ? manual.probeErrorKind : (prev?.probeErrorKind ?? null),
            groups: [g.name],
            sessionUploadBytes: prev?.sessionUploadBytes ?? 0,
            sessionDownloadBytes: prev?.sessionDownloadBytes ?? 0,
            todayUploadBytes: liveTraffic?.uploadBytes ?? prev?.todayUploadBytes ?? 0,
            todayDownloadBytes: liveTraffic?.downloadBytes ?? prev?.todayDownloadBytes ?? 0,
            latencyHistory:
              prev && prev.latencyHistory.length > 0
                ? [...prev.latencyHistory]
                : manual && manual.delayMs > 0
                  ? [manual.delayMs]
                  : m.delayMs
                    ? [m.delayMs]
                    : [],
          });
        }
      }
      const restoredLastProbeAtMs = computeGroupLastProbeAtMs(
        g.name,
        rawGroupSkeletons,
        this.manualProbeObservations,
      );
      return {
        name: g.name,
        kind,
        selected: g.selected || members[0] || '',
        lastProbeAtMs: Math.max(previousGroupByName.get(g.name)?.lastProbeAtMs ?? 0, restoredLastProbeAtMs),
        members,
      };
    });

    this.nodes = [...nodeMap.values()];
    if (this.nodes.length > 0 && this.profiles.some((p) => p.active && p.nodeCount === 0)) {
      this.profiles = this.profiles.map((p) =>
        p.active && p.nodeCount === 0 ? { ...p, nodeCount: this.nodes.length } : p,
      );
    }
    if (this.groups.length > 0 && !this.groups.some((g) => g.name === this.activeGroupName)) {
      this.activeGroupName = this.groups[0].name;
    }
    if (this.nodes.length >= 24) {
      performance.clearMeasures('znet.mobile.node-projection');
      performance.measure('znet.mobile.node-projection', { start: projectionStarted });
    }
  }

  // ── User Actions ─────────────────────────────────────────────────────

  showToast(
    message: string,
    highlightOrOptions?: string | MobileToastOptions,
    tone?: MobileToastTone,
  ) {
    this.toast = createMobileToastPayload(++this.toastSeq, message, highlightOrOptions, tone);
    const durationMs =
      typeof highlightOrOptions === 'object' &&
      highlightOrOptions !== null &&
      typeof highlightOrOptions.durationMs === 'number' &&
      highlightOrOptions.durationMs > 0
        ? highlightOrOptions.durationMs
        : MOBILE_TOAST_DURATION_MS;
    if (this.toastTimer != null) window.clearTimeout(this.toastTimer);
    this.toastTimer = window.setTimeout(() => {
      this.toast = null;
      this.toastTimer = null;
    }, durationMs);
  }

  beginProgressToast(
    key: string,
    message: string,
    percent: number | null = null,
    stage?: SubscriptionSyncStage | string,
  ) {
    if (this.toastTimer != null) {
      window.clearTimeout(this.toastTimer);
      this.toastTimer = null;
    }
    this.toast = resolveNextProgressToastState(
      // The key identifies the operation type, not this invocation. A new id
      // also remounts the SVG so its previous dash offset cannot animate back.
      null,
      () => ++this.toastSeq,
      key,
      message,
      percent,
      stage,
    );
  }

  updateProgressToast(
    key: string,
    message: string,
    percent?: number | null,
    stage?: SubscriptionSyncStage | string,
  ) {
    if (this.toast?.persistentKey === key) {
      if (this.toast.justCompleted) return;
      this.toast = resolveNextProgressToastState(
        this.toast,
        () => ++this.toastSeq,
        key,
        message,
        percent,
        stage,
      );
      return;
    }
    this.beginProgressToast(key, message, percent ?? null, stage);
  }

  completeProgressToast(key: string, message: string, highlight?: string) {
    if (this.toastTimer != null) {
      window.clearTimeout(this.toastTimer);
      this.toastTimer = null;
    }
    if (this.toast?.persistentKey === key) {
      this.toast = {
        ...this.toast,
        tone: 'success',
        message,
        ...(highlight !== undefined ? { highlight } : { highlight: undefined }),
        progressPercent: 100,
        progressStage: 'completed',
        justCompleted: true,
        messageSeq: (this.toast.messageSeq ?? 0) + 1,
      };
    } else {
      this.toast = {
        id: ++this.toastSeq,
        message,
        ...(highlight !== undefined ? { highlight } : {}),
        tone: 'success',
        persistentKey: key,
        progressPercent: 100,
        progressStage: 'completed',
        justCompleted: true,
        messageSeq: 1,
      };
    }
    this.toastTimer = window.setTimeout(() => {
      this.toast = null;
      this.toastTimer = null;
    }, MOBILE_TOAST_DURATION_MS);
  }

  cancelProgressToast(key: string) {
    if (this.toast?.persistentKey !== key) return;
    if (this.toastTimer != null) {
      window.clearTimeout(this.toastTimer);
      this.toastTimer = null;
    }
    this.toast = null;
  }

  clearToast(options?: { preserveProgress?: boolean }) {
    if (
      options?.preserveProgress &&
      this.toast &&
      (this.toast.tone === 'progress' || this.toast.justCompleted)
    ) {
      return;
    }
    if (this.toastTimer != null) {
      window.clearTimeout(this.toastTimer);
      this.toastTimer = null;
    }
    this.toast = null;
  }

  private async listenForImportProgress(requestId: string, key: string, importing: boolean, current = () => true) {
    try {
      return await listenSubscriptionConfigProgress(requestId, (event) => {
        if (!current()) return;
        if (importing && (!this.importBusy || key !== 'sub-import:' + this.importSeq)) return;
        const stage = event.stage === 'saving_config' ? 'applying_config' : event.stage;
        const percent = event.stage === 'loading_rules' && event.total > 0
          ? 40 + Math.floor(45 * event.completed / event.total) : null;
        const label = launchProgressLabel(event);
        if (importing) this.activeImportStageLabel = label;
        if (this.toast?.persistentKey !== key) this.beginProgressToast(key, label, percent, stage);
        else this.updateProgressToast(key, label, percent, stage);
      });
    } catch {
      return null;
    }
  }

  private profileSelectionGeneration = 0;
  private selectionInFlight = $state(false);
  private profileListSeq = 0;
  private profileReceiptEpoch = 0;
  private selectionUnconfirmed = $state(false);

  // A background snapshot may see our reservation before the IPC returns.
  // Its owner verifies the terminal receipt; a read never clears a lost receipt.
  private activationWrite: { id: string; revision?: number } | null = null;
  private refreshCandidates = new Map<string, number>();

  private observeActivation(app: AppConfig) {
    const marker = app.pendingProxyConfigActivation;
    if (!marker) return;
    const write = this.activationWrite;
    if (!write || marker.targetId !== write.id || (write.revision != null && marker.targetRevision !== write.revision)) {
      this.selectionUnconfirmed = true;
    }
  }

  private async activationRequest<T>(id: string, revision: number | undefined, send: () => Promise<T>) {
    this.activationWrite = { id, revision };
    this.profileReceiptEpoch++;
    try {
      return await send();
    } catch (error) {
      if (isUnknownConfigApply(error) && isBlockedByUnconfirmedRow(error)) throw { code: 'conflict' };
      throw error;
    } finally {
      this.activationWrite = null;
      this.profileReceiptEpoch++;
    }
  }

  private acceptConfigReceipt(config: ProxyConfig, activeId = this.profiles.find(p => p.active)?.id ?? null) {
    const current = this.profiles.find(p => p.id === config.id);
    if (current?.revision != null && config.revision < current.revision) return;
    this.profileReceiptEpoch++;
    const row = projectMobileProfile(config, activeId);
    const next = this.profiles.map(p => p.id === row.id ? row : { ...p, active: p.id === activeId });
    // The host assigns new configs the next position; updates keep their slot.
    if (!current) next.push(row);
    this.profiles = next;
    this.reconcilePreview([config]);
  }

  private async selectImportedProfile(saved: ProxyConfig, guard: ProfileOperationGuard, current: () => boolean): Promise<boolean> {
    const id = saved.id;
    if (!current() || guard.expectedActiveId !== null || saved.subscription?.routingState != null ||
        this.selectionInFlight || this.runtimeWriteLocked) return false;
    this.selectionInFlight = true;
    let verifying = false;
    try {
      const outcome = await this.activationRequest(id, guard.expectedRevision, () => setActiveProxyConfig(id, guard));
      verifying = true;
      await this.verifySelection(saved, outcome, guard);
      return true;
    } catch (error) {
      const code = (error as { code?: string } | null)?.code;
      if (verifying || !['conflict', 'not_found', 'invalid_argument', 'config_apply_failed'].includes(code ?? '')) {
        this.selectionUnconfirmed = true;
        throw { code: 'config_apply_uncertain' };
      }
      throw error;
    } finally {
      this.selectionInFlight = false;
    }
  }

  get runtimeWriteLocked() {
    const active = this.explicitActiveProfile;
    return this.selectionUnconfirmed || Boolean(active && (active.subscriptionPending || subscriptionUnconfirmed(active.id)));
  }

  // Native runtime revision and database revision are distinct. Compare the former
  // only with itself across the readback, never with a profile row counter.
  private async appliedInstance(id: string, outcome?: ApplyOutcome | null) {
    if (outcome?.status !== 'succeeded') return null;
    const live = await getMobilePlatformSnapshot();
    if (live.kernelState !== 'ready' || live.profileId !== id || !live.configRevision ||
        !live.coreInstanceId || live.coreInstanceId !== outcome.coreInstanceId) throw { code: 'config_apply_uncertain' };
    return live.configRevision;
  }

  private async verifySelection(saved: ProxyConfig, outcome: ApplyOutcome, guard: ProfileOperationGuard) {
    const id = saved.id;
    if (!id || outcome?.profileId !== id || outcome.trigger !== 'switch-config' ||
        (outcome.status !== 'not-submitted' && outcome.status !== 'succeeded') ||
        (outcome.status === 'succeeded' && outcome.configRevision !== String(saved.revision)) ||
        (outcome.status === 'not-submitted' && (outcome.coreInstanceId != null || outcome.configRevision != null))) {
      throw { code: 'config_apply_uncertain' };
    }
    const revision = await this.appliedInstance(id, outcome);
    const { config, pending, active, hostGeneration } = await this.readProfile(id);
    if (guard.expectedSelectionGeneration == null || hostGeneration !== guard.expectedSelectionGeneration + Number(guard.expectedActiveId !== id) ||
        pending || config.subscription?.routingState != null || active !== id || config.revision !== saved.revision || this.runtimeWriteLocked ||
        config.subscription?.url !== saved.subscription?.url || Boolean(config.managedSource) !== Boolean(saved.managedSource) ||
        (config.content == null && !config.managedSource?.sealed) || subscriptionUnconfirmed(id) ||
        revision !== await this.appliedInstance(id, outcome)) throw { code: 'config_apply_uncertain' };
    this.acceptConfigReceipt(config, id);
  }

  private get activationHint() {
    if (this.hasActiveProfile) return '请先核对当前配置和运行状态';
    if (this.profiles.some(p => p.routingState != null)) return '路由尚未就绪，请检查同步详情或选择其他配置';
    return this.profiles.length ? '请先选择可用配置' : '请先导入配置文件';
  }

  private async ensureActiveProfile(): Promise<boolean> {
    if (this.demoMode) return this.profiles.length > 0;
    if (this.selectionInFlight || this.runtimeWriteLocked || this.importBusy) return false;
    if (this.explicitActiveProfile) {
      const id = this.explicitActiveProfile.id;
      const check = await this.readProfile(id).catch(() => null);
      return check?.active === id && check.config.subscription?.routingState == null && !check.pending &&
        !this.selectionInFlight && !this.importBusy && !this.runtimeWriteLocked;
    }
    const candidate = () => resolveFallbackActivatableProfileId(this.profiles.filter(p => !this.subscriptionLocked(p)));
    let fallbackId = candidate();
    if (!fallbackId && this.profiles.length === 0 && hasTauriBackend()) {
      try {
        const epoch = this.profileReceiptEpoch;
        const [configs, settings] = await Promise.all([listProxyConfigs(), getAppConfig()]);
        if (epoch !== this.profileReceiptEpoch || this.selectionInFlight || this.importBusy) return false;
        this.profiles = configs.filter(config => config.content != null || config.managedSource || config.subscription)
          .map(config => projectMobileProfile(config, settings.activeProxyConfigId));
        if (settings.pendingProxyConfigActivation) {
          this.selectionUnconfirmed = true;
          return false;
        }
        const selected = this.profiles.find(p => p.active);
        if (selected) {
          if (this.subscriptionLocked(selected)) return false;
          await this.refreshAll();
          return this.profiles.some(p => p.active && p.id === selected.id) && !this.runtimeWriteLocked;
        }
        fallbackId = candidate();
      } catch {
        return false;
      }
    }
    if (!fallbackId) return false;
    return this.selectProfile(fallbackId, true);
  }


  private openErrorSheet(options: {
    title: string;
    message: string;
    detail?: string;
    retryLabel?: string;
    onRetry?: () => void | Promise<unknown>;
  }) {
    mobileNav.openSheet({
      kind: 'error',
      ...options,
    });
  }


  async retryDisconnect(): Promise<boolean> {
    this.lastActionError = null;
    this.inlineStatusHint = null;
    this.lastConfirmedConnected = false;
    this.userInitiatedDisconnect = true;
    this.writePersistedConnectedMarker(false);
    if (DEV_DEMO_ALLOWED && this.demoMode) {
      if (this.demoConnectTimer != null) {
        window.clearTimeout(this.demoConnectTimer);
        this.demoConnectTimer = null;
      }
      this.demoConnState = 'disconnected';
      if (mobileNav.sheet?.kind === 'error') {
        mobileNav.closeSheet();
      }
      this.showToast('代理连接已断开', { tone: 'off' });
      return true;
    }

    if (this.platform?.mobile && this.vpnSupported) {
      await Promise.allSettled([guiState.refreshConnectionStatus(), this.refreshAll()]);
      if (!this.isConnected && !this.isConnecting) {
        this.resetLiveSessionTelemetry();
        if (mobileNav.sheet?.kind === 'error') {
          mobileNav.closeSheet();
        }
        this.showToast('代理连接已断开', { tone: 'off' });
        return true;
      }
      const opToken = ++this.mobileOpSeq;
      this.activeMobileOpToken = opToken;
      this.activeMobileOpKind = 'disconnect';
      this.bumpLiveSessionEpoch();
      try {
        await guiDisconnect();
        this.bumpLiveSessionEpoch();
        await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
        if (this.activeMobileOpToken !== opToken) {
          return false;
        }
        this.activeMobileOpToken = null;
        this.activeMobileOpKind = null;
        if (!this.isConnected) {
          this.reconcileConnectionState({ notifyIfUnexpected: false });
          this.resetLiveSessionTelemetry();
          if (mobileNav.sheet?.kind === 'error') {
            mobileNav.closeSheet();
          }
          this.showToast('代理连接已断开', { tone: 'off' });
        }
        return !this.isConnected;
      } catch (err) {
        if (this.activeMobileOpToken !== opToken) {
          return false;
        }
        await Promise.allSettled([guiState.refreshConnectionStatus(), this.refreshAll()]);
        if (this.activeMobileOpToken !== opToken) {
          return false;
        }
        const message = formatMobileErrorMessage(err, '断开 VPN 失败，请重试');
        const disposition = resolveDisconnectFailureDisposition({
          isConnected: this.isConnected,
          isConnecting: this.isConnecting,
          errorMessage: message,
        });
        this.activeMobileOpToken = null;
        this.activeMobileOpKind = null;
        if (disposition.treatAsDisconnected) {
          this.resetLiveSessionTelemetry();
          this.lastActionError = null;
          if (mobileNav.sheet?.kind === 'error') {
            mobileNav.closeSheet();
          }
          this.showToast(disposition.toastMessage ?? '代理连接已断开', { tone: 'off' });
          return true;
        }
        this.lastActionError = disposition.message;
        this.openErrorSheet({
          title: '断开失败',
          message: disposition.message,
          detail: disposition.message,
          onRetry: () => this.retryDisconnect(),
        });
        return false;
      } finally {
        if (this.activeMobileOpToken === opToken) {
          this.activeMobileOpToken = null;
          this.activeMobileOpKind = null;
        }
      }
    }

    await Promise.allSettled([guiState.refreshConnectionStatus(), this.refreshAll()]);
    if (!this.isConnected && !this.isConnecting) {
      this.resetLiveSessionTelemetry();
      if (mobileNav.sheet?.kind === 'error') {
        mobileNav.closeSheet();
      }
      this.showToast('代理连接已断开', { tone: 'off' });
      return true;
    }
    this.bumpLiveSessionEpoch();
    try {
      if (this.platform?.mobile) {
        await guiDisconnect();
      } else {
        await stopCoreProcess();
      }
      await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
      if (!this.isConnected) {
        this.resetLiveSessionTelemetry();
        if (mobileNav.sheet?.kind === 'error') {
          mobileNav.closeSheet();
        }
        this.showToast('代理连接已断开', { tone: 'off' });
      }
      return !this.isConnected;
    } catch (err) {
      await Promise.allSettled([guiState.refreshConnectionStatus(), this.refreshAll()]);
      const message = formatMobileErrorMessage(err, '停止代理内核失败，请重试');
      const disposition = resolveDisconnectFailureDisposition({
        isConnected: this.isConnected,
        isConnecting: this.isConnecting,
        errorMessage: message,
      });
      if (disposition.treatAsDisconnected) {
        this.resetLiveSessionTelemetry();
        this.lastActionError = null;
        if (mobileNav.sheet?.kind === 'error') {
          mobileNav.closeSheet();
        }
        this.showToast(disposition.toastMessage ?? '代理连接已断开', { tone: 'off' });
        return true;
      }
      this.lastActionError = disposition.message;
      this.openErrorSheet({
        title: '断开失败',
        message: disposition.message,
        detail: disposition.message,
        onRetry: () => this.retryDisconnect(),
      });
      return false;
    }
  }

  private checkingConnect = false;

  private connectionInProgress() {
    return this.isConnecting || guiState.connection?.state === 'connecting' ||
      ['starting', 'recovering', 'stopping'].includes(this.platform?.kernelState ?? '') ||
      ['starting', 'recovering', 'stopping'].includes(guiState.connection?.stage ?? '');
  }

  private canRetryConnect() {
    return !this.mobileConnecting && !this.isConnected && !this.connectionInProgress() &&
      !guiState.isDisconnecting && !guiState.isProcessRunning && !this.liveVpnStatusInFlight;
  }

  async connect(): Promise<boolean> {
    if (this.demoMode) return !this.isConnected && !this.isConnecting && this.togglePower(true);
    if (this.checkingConnect || !this.canRetryConnect()) return false;
    this.checkingConnect = true;
    try {
      const epoch = this.liveSessionEpoch;
      const seq = ++this.platformRequestSeq;
      const previous = guiState.connection;
      const [snapshot] = await Promise.all([getMobilePlatformSnapshot(), guiState.refreshConnectionStatus()]);
      const status = guiState.connection;
      if (seq !== this.platformRequestSeq || !this.commitPlatformSnapshot(snapshot, epoch, seq) ||
          !this.canRetryConnect() || !status || status === previous || guiState.connectionError ||
          status.state !== 'disconnected' || (status.stage && status.stage !== 'disconnected') ||
          (snapshot.mobile && (snapshot.kernelState !== 'idle' || snapshot.vpnState !== 'off'))) return false;
      return await this.togglePower(true);
    } catch {
      this.showToast('无法核对连接状态，请刷新后重试', { tone: 'error' });
      return false;
    } finally {
      this.checkingConnect = false;
    }
  }

  async togglePower(connectOnly = false): Promise<boolean> {
    const seq = this.platformRequestSeq;
    const stillIdle = () => seq === this.platformRequestSeq && this.canRetryConnect() &&
      !guiState.connectionError && guiState.connection?.state === 'disconnected';
    this.inlineStatusHint = null;
    this.lastActionError = null;

    const mobileCanDisconnect =
      Boolean(this.platform?.mobile && this.vpnSupported) &&
      shouldMobilePowerToggleDisconnect({
        isConnected: this.isConnected,
        isConnecting: this.isConnecting,
        vpnState: this.platform?.vpnState,
        connectionStage: guiState.connection?.stage,
      });

    if (!mobileCanDisconnect) {
      if (!this.isConnected && !this.isConnecting && this.profiles.length === 0) {
        this.showToast('请先导入配置文件', { tone: 'error' });
        return false;
      }
    }

    if (DEV_DEMO_ALLOWED && this.demoMode) {
      if (this.demoConnState === 'connected' || this.demoConnState === 'connecting') {
        if (this.demoConnectTimer != null) {
          window.clearTimeout(this.demoConnectTimer);
          this.demoConnectTimer = null;
        }
        this.demoConnState = 'disconnected';
        this.showToast('代理连接已断开', { tone: 'off' });
        return true;
      }
      this.demoConnState = 'connecting';
      if (this.demoConnectTimer != null) {
        window.clearTimeout(this.demoConnectTimer);
      }
      this.demoConnectTimer = window.setTimeout(() => {
        this.demoConnectTimer = null;
        if (this.demoConnState === 'connecting') {
          this.demoConnState = 'connected';
          this.showToast('代理连接已建立', { tone: 'success' });
        }
      }, 950);
      return true;
    }

    if (this.platform?.mobile && !this.vpnSupported) {
      this.inlineStatusHint = '安卓内核尚未接入';
      return false;
    }

    if (this.platform?.mobile && this.vpnSupported) {
      const opAction = resolveMobilePowerOpAction({
        mobileCanDisconnect,
        activeOpToken: this.activeMobileOpToken,
        activeOpKind: this.activeMobileOpKind,
      });
      if (opAction === 'ignore') {
        return false;
      }
      if (opAction === 'disconnect') {
        if (connectOnly) return false;
        this.lastConfirmedConnected = false;
        this.userInitiatedDisconnect = true;
        this.writePersistedConnectedMarker(false);
        const opToken = ++this.mobileOpSeq;
        this.activeMobileOpToken = opToken;
        this.activeMobileOpKind = 'disconnect';
        this.bumpLiveSessionEpoch();
        try {
          await guiDisconnect();
          this.bumpLiveSessionEpoch();
          await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
          if (this.activeMobileOpToken !== opToken) {
            return false;
          }
          this.activeMobileOpToken = null;
          this.activeMobileOpKind = null;
          if (!this.isConnected) {
            this.reconcileConnectionState({ notifyIfUnexpected: false });
            this.resetLiveSessionTelemetry();
            if (mobileNav.sheet?.kind === 'error') {
              mobileNav.closeSheet();
            }
            this.showToast('代理连接已断开', { tone: 'off' });
          }
          return !this.isConnected;
        } catch (err) {
          if (this.activeMobileOpToken !== opToken) {
            return false;
          }
          await Promise.allSettled([guiState.refreshConnectionStatus(), this.refreshAll()]);
          if (this.activeMobileOpToken !== opToken) {
            return false;
          }
          const message = formatMobileErrorMessage(err, '断开 VPN 失败，请重试');
          const disposition = resolveDisconnectFailureDisposition({
            isConnected: this.isConnected,
            isConnecting: this.isConnecting,
            errorMessage: message,
          });
          this.activeMobileOpToken = null;
          this.activeMobileOpKind = null;
          if (disposition.treatAsDisconnected) {
            this.resetLiveSessionTelemetry();
            this.lastActionError = null;
            if (mobileNav.sheet?.kind === 'error') {
              mobileNav.closeSheet();
            }
            this.showToast(disposition.toastMessage ?? '代理连接已断开', { tone: 'off' });
            return true;
          }
          this.lastActionError = disposition.message;
          this.openErrorSheet({
            title: '断开失败',
            message: disposition.message,
            detail: disposition.message,
            onRetry: () => this.retryDisconnect(),
          });
          return false;
        } finally {
          if (this.activeMobileOpToken === opToken) {
            this.activeMobileOpToken = null;
            this.activeMobileOpKind = null;
          }
        }
      }

      if (!(await this.ensureActiveProfile())) {
        this.showToast(this.activationHint, { tone: 'error' });
        return false;
      }

      if (connectOnly && !stillIdle()) return false;
      const opToken = ++this.mobileOpSeq;
      this.userInitiatedDisconnect = false;
      this.activeMobileOpToken = opToken;
      this.activeMobileOpKind = 'connect';
      this.bumpLiveSessionEpoch();
      try {
        await guiConnect();
        if (this.activeMobileOpToken !== opToken) {
          return false;
        }
        await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
        if (this.activeMobileOpToken !== opToken) {
          return false;
        }
        this.activeMobileOpToken = null;
        this.activeMobileOpKind = null;
        if (!this.isConnected) {
          if (this.connectionInProgress()) return false;
          const message = '未能建立连接，请检查网络权限与配置状态后重试。';
          this.lastActionError = message;
          this.openErrorSheet({
            title: '连接失败',
            message,
            detail: mobileConnectStatusDetail(),
            onRetry: () => this.connect(),
          });
          return false;
        }
        if (mobileNav.sheet?.kind === 'error') {
          mobileNav.closeSheet();
        }
        this.reconcileConnectionState({ notifyIfUnexpected: false });
        this.showToast('代理连接已建立', { tone: 'success' });
        return true;
      } catch (err) {
        if (this.activeMobileOpToken !== opToken) {
          return false;
        }
        const message = '未能建立连接，请检查配置与网络权限后重试。';
        const details = (err as { details?: { reason?: string; runtimeReason?: string } } | null)?.details;
        const dnsError = details?.reason === 'kernel_dns_validation' || details?.reason === 'kernel_dns_schema';
        const shutdownUnconfirmed = isUnknownConfigApply(err) || [
          'previous_runtime_stop_unconfirmed', 'runtime_stop_failed', 'previous_runtime_stop_in_progress', 'stop_timeout_in_progress',
        ].includes(details?.runtimeReason ?? '');
        const diagnosticDetail = mobileConnectFailureDetail(err);
        this.lastActionError = message;
        this.activeMobileOpToken = null;
        this.activeMobileOpKind = null;
        this.reconcileConnectionState({ notifyIfUnexpected: false });
        this.openErrorSheet({
          title: '连接失败',
          message,
          detail: diagnosticDetail ?? message,
          ...(dnsError ? { retryLabel: '修复 DNS', onRetry: () => mobileNav.open('dns') }
            : shutdownUnconfirmed ? { retryLabel: '刷新核对', onRetry: () => this.refreshAuthoritativeVpnStatus() }
            : { onRetry: () => this.connect() }),
        });
        // A failed action is already settled. Unrelated observations may hang
        // and must not hide its feedback or keep the original action pending.
        void this.refreshAuthoritativeVpnStatus();
        return false;
      } finally {
        if (this.activeMobileOpToken === opToken) {
          this.activeMobileOpToken = null;
          this.activeMobileOpKind = null;
        }
      }
    }

    if (this.isConnected || this.isConnecting) {
      if (connectOnly) return false;
      this.lastConfirmedConnected = false;
      this.userInitiatedDisconnect = true;
      this.writePersistedConnectedMarker(false);
      this.bumpLiveSessionEpoch();
      try {
        if (this.platform?.mobile) {
          await guiDisconnect();
        } else {
          await stopCoreProcess();
        }
        await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
        if (!this.isConnected) {
          this.reconcileConnectionState({ notifyIfUnexpected: false });
          this.resetLiveSessionTelemetry();
          if (mobileNav.sheet?.kind === 'error') {
            mobileNav.closeSheet();
          }
          this.showToast('代理连接已断开', { tone: 'off' });
        }
        return !this.isConnected;
      } catch (err) {
        await Promise.allSettled([guiState.refreshConnectionStatus(), this.refreshAll()]);
        const message = formatMobileErrorMessage(err, '停止代理内核失败，请重试');
        const disposition = resolveDisconnectFailureDisposition({
          isConnected: this.isConnected,
          isConnecting: this.isConnecting,
          errorMessage: message,
        });
        if (disposition.treatAsDisconnected) {
          this.resetLiveSessionTelemetry();
          this.lastActionError = null;
          if (mobileNav.sheet?.kind === 'error') {
            mobileNav.closeSheet();
          }
          this.showToast(disposition.toastMessage ?? '代理连接已断开', { tone: 'off' });
          return true;
        }
        this.lastActionError = disposition.message;
        this.openErrorSheet({
          title: '断开失败',
          message: disposition.message,
          detail: disposition.message,
          onRetry: () => this.retryDisconnect(),
        });
        return false;
      }
    }

    if (this.hasActiveProfile || (guiState.selfTest && !guiState.selfTest.activeProxyConfigId)) {
      const healed = await this.ensureActiveProfile();
      if (!healed) {
        this.showToast(this.activationHint, { tone: 'error' });
        return false;
      }
    }

    if (!guiState.canStartCore) {
      if (guiState.isProcessRunning) {
        return true;
      }
      if (guiState.blockingIssues[0] || guiState.connectionError || guiState.connection?.message) {
        const reason = '请检查当前配置和内核状态后重试。';
        this.lastActionError = reason;
        this.openErrorSheet({
          title: '无法启动内核',
          message: reason,
          detail: reason,
          onRetry: () => this.connect(),
        });
      } else {
        this.inlineStatusHint = this.platform?.mobile ? '安卓内核尚未接入' : '内核尚未就绪';
      }
      return false;
    }

    // Power ON must start ONLY the proxy core without auto-restoring TUN or enabling system proxy.
    if (guiState.savedTunEnabled === true && !guiState.isTunEnabled) {
      await updateAppConfig({ systemProxy: { tun: { enabled: false } } }).catch(() => undefined);
    }

    if (connectOnly && !stillIdle()) return false;
    this.userInitiatedDisconnect = false;
    await guiState.startCore();
    await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
    if (!this.isConnected) {
      if (this.connectionInProgress()) return false;
      const actualError =
        guiState.connectionError ||
        guiState.connection?.message;
      if (!actualError && guiState.connection?.coreAvailable === false) {
        this.inlineStatusHint = this.platform?.mobile ? '安卓内核尚未接入' : '内核尚未就绪';
        return false;
      }
      const message = '未能启动代理内核，请检查配置与运行环境后重试。';
      this.lastActionError = message;
      this.openErrorSheet({
        title: '连接失败',
        message,
        detail: actualError || undefined,
        onRetry: () => this.connect(),
      });
      return false;
    }
    if (mobileNav.sheet?.kind === 'error') {
      mobileNav.closeSheet();
    }
    this.showToast('代理连接已建立', { tone: 'success' });
    return true;
  }

  async setProxyMode(mode: ProxyMode): Promise<boolean> {
    if (this.switchingProxyMode) return false;
    this.lastActionError = null;
    this.inlineStatusHint = null;
    this.onboardingPreviewMode = null;
    if (this.demoMode) {
      this.demoProxyMode = mode;
      if (this.demoConnectionsForModeFn && this.demoBaseConnections.length > 0) {
        this.connections = this.demoConnectionsForModeFn(mode, this.demoBaseConnections);
      }
      return true;
    }
    this.switchingProxyMode = true;
    try {
      if (!(await this.ensureActiveProfile())) {
        if (!this.hasActiveProfile && mode === 'rule') return true;
        this.showToast('请先核对当前配置后再切换模式', { tone: 'error' });
        return false;
      }
      const res = await guiState.setProxyMode(mode, { notify: false });
      if (!res.ok) {
        const msg = formatMobileErrorMessage(res.message, '模式切换未确认，请检查内核状态');
        this.lastActionError = msg;
        this.showToast(msg, { tone: 'error' });
        return false;
      }
      return true;
    } finally {
      this.switchingProxyMode = false;
    }
  }

  async setSystemProxyEnabled(enabled: boolean) {
    this.inlineStatusHint = null;
    if (this.demoMode) {
      this.demoSystemProxyEnabled = enabled;
      this.showToast(enabled ? '系统代理已开启' : '系统代理已关闭', {
        tone: enabled ? 'info' : 'off',
      });
      return;
    }
    if (!this.systemProxySupported) {
      this.showToast(
        this.platform?.platform === 'android' && this.platform.bundledKernelAvailable
          ? '系统代理需要 Android 10 及以上版本'
          : '当前平台暂不支持系统代理',
        { tone: 'error' },
      );
      return;
    }
    if (this.platform?.mobile) {
      if (guiState.isSwitchingSystemProxy) {
        return;
      }
      if (enabled && !(await this.ensureActiveProfile())) {
        this.showToast(this.activationHint, { tone: 'error' });
        return;
      }
      if (enabled && this.appBypassRequiresSelection) {
        this.showToast('分应用代理处于「经过代理」模式，请至少选择 1 个应用后再开启系统代理', {
          tone: 'error',
        });
        return;
      }
      guiState.isSwitchingSystemProxy = true;
      try {
        const receipt = enabled
          ? await enableSystemProxyCommand()
          : await disableSystemProxyCommand();
        await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
        const outcome = resolveAndroidSystemProxyToggleOutcome({
          desiredEnabled: enabled,
          receipt,
          refreshedEnabled: guiState.connection ? guiState.isSystemProxyEnabled : null,
          refreshError: guiState.connectionError,
        });
        this.showToast(outcome.message, { tone: outcome.tone });
      } catch (err) {
        await Promise.allSettled([guiState.refreshConnectionStatus(), this.refreshAll()]);
        this.showToast(
          formatMobileErrorMessage(err, enabled ? '开启系统代理失败' : '关闭系统代理失败'),
          { tone: 'error' },
        );
      } finally {
        guiState.isSwitchingSystemProxy = false;
        this.reconcileConnectionState({ notifyIfUnexpected: false });
      }
      return;
    }
    const res = enabled
      ? await guiState.enableSystemProxy({ notify: false })
      : await guiState.disableSystemProxy({ notify: false });
    if (!res.ok) {
      this.showToast(res.message || '系统代理切换失败', { tone: 'error' });
      return;
    }
    this.showToast(enabled ? '系统代理已开启' : '系统代理已关闭', {
      tone: enabled ? 'info' : 'off',
    });
  }

  async setTunEnabled(enabled: boolean) {
    this.inlineStatusHint = null;
    if (this.demoMode) {
      this.demoTunEnabled = enabled;
      this.showToast(enabled ? 'TUN 模式已开启' : 'TUN 模式已关闭', {
        tone: enabled ? 'info' : 'off',
      });
      return;
    }
    if (this.platform?.mobile && !this.vpnSupported) {
      this.showToast('Android TUN 接管能力尚未接入', { tone: 'error' });
      return;
    }
    if (this.platform?.mobile && this.vpnSupported) {
      if (guiState.isSwitchingTun) {
        return;
      }
      if (enabled && !(await this.ensureActiveProfile())) {
        this.showToast(this.activationHint, { tone: 'error' });
        return;
      }
      if (enabled && this.appBypassRequiresSelection) {
        this.showToast('分应用代理处于「经过代理」模式，请至少选择 1 个应用后再开启 TUN', {
          tone: 'error',
        });
        return;
      }
      guiState.isSwitchingTun = true;
      try {
        if (enabled) {
          // Proactively request Android 13+ POST_NOTIFICATIONS before launching the foreground
          // VpnService when not yet asked; denial is non-blocking and never prevents VPN startup.
          try {
            const currentNotif = await checkRuntimePermission('notifications');
            this.notificationPermissionStatus = currentNotif.status;
            if (currentNotif.status === 'prompt') {
              const requestedNotif = await requestRuntimePermission('notifications');
              this.notificationPermissionStatus = requestedNotif.status;
              if (
                requestedNotif.status === 'denied' ||
                requestedNotif.status === 'permanently_denied'
              ) {
                this.showToast('未授予通知权限，VPN 状态通知可能被隐藏，不影响代理使用', {
                  tone: 'info',
                });
              }
            }
          } catch {
            // Notification permission probe must never block VPN authorization or startup.
          }
        }
        const receipt = enabled
          ? await enableAndroidTun()
          : await disableAndroidTun();
        if (receipt && typeof receipt.enabled === 'boolean') {
          guiState.acceptTunStatusReceipt(receipt);
          this.appBypassPendingApply = false;
          this.appBypassAppliedFingerprint = receipt.enabled
            ? computeAppBypassFingerprint(this.appBypassMode, this.selectedBypassPackages)
            : null;
        }
        await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
        const outcome = resolveAndroidTunToggleOutcome({
          desiredEnabled: enabled,
          receipt,
          refreshedStatus: guiState.tunStatus,
          refreshError: guiState.tunStatusError,
        });
        this.showToast(outcome.message, { tone: outcome.tone });
      } catch (err) {
        await Promise.allSettled([guiState.refreshTunStatus(), this.refreshAll()]);
        this.showToast(
          formatMobileErrorMessage(err, enabled ? '开启 TUN 失败' : '关闭 TUN 失败'),
          { tone: 'error' },
        );
      } finally {
        guiState.isSwitchingTun = false;
        this.reconcileConnectionState({ notifyIfUnexpected: false });
      }
      return;
    }
    const res = enabled
      ? await guiState.enableTun({ notify: false })
      : await guiState.disableTun({ notify: false });
    if (!res.ok) {
      this.showToast(res.message || 'TUN 切换失败', { tone: 'error' });
      return;
    }
    this.showToast(enabled ? 'TUN 模式已开启' : 'TUN 模式已关闭', {
      tone: enabled ? 'info' : 'off',
    });
  }

  private async readProfile(id: string) {
    const epoch = this.profileReceiptEpoch;
    const [config, app] = await Promise.all([getProxyConfig(id), getAppConfig()]);
    if (!id.trim() || config?.id !== id || !Number.isSafeInteger(config.revision) || config.revision < 1 ||
        (app.selectionGeneration !== undefined && (!Number.isSafeInteger(app.selectionGeneration) || app.selectionGeneration < 0)) ||
        !(app.activeProxyConfigId === null || (typeof app.activeProxyConfigId === 'string' && app.activeProxyConfigId.trim()))) throw new Error();
    if (epoch === this.profileReceiptEpoch) {
      if (app.pendingProxyConfigActivation) this.observeActivation(app);
      const marker = config.subscription?.pendingApply;
      if (marker && (!this.refreshCandidates.has(id) || this.refreshCandidates.get(id) !== marker.candidateRevision)) {
        recordSubscriptionError(id, { code: 'config_apply_uncertain' });
      }
    }
    return { config, active: app.activeProxyConfigId, hostGeneration: app.selectionGeneration,
      pending: Boolean(app.pendingProxyConfigActivation || config.subscription?.pendingApply || subscriptionHistory(config.subscription)?.unknown) };
  }

  private reviewProfile(uncertain: boolean, subscription = false) {
    this.openErrorSheet({
      title: uncertain ? subscription ? '订阅结果未确认' : '结果未确认' : '请核对配置',
      message: uncertain ? '结果未确认，请核对已保存配置和运行状态。' : '配置正在同步或状态已变化，请核对。',
      retryLabel: '刷新核对',
      // Reading a list is not proof of application. Never clear a session lock here.
      onRetry: () => this.refreshAll(),
    });
  }

  private profileViewCurrent() {
    const session = this.liveSessionEpoch;
    const stack = mobileNav.currentStack;
    const tab = mobileNav.activeTab;
    const sheet = mobileNav.sheet;
    const seq = mobileNav.buildHistoryMeta(false).mobileNavSeq;
    return () => session === this.liveSessionEpoch && mobileNav.activeTab === tab &&
      mobileNav.currentStack === stack && mobileNav.sheet === sheet && mobileNav.buildHistoryMeta(false).mobileNavSeq === seq;
  }

  private offerSync(id: string, guard: ProfileOperationGuard, reason: unknown, retry: boolean, detail?: unknown) {
    const generation = this.profileSelectionGeneration;
    const session = this.liveSessionEpoch;
    const stack = mobileNav.currentStack;
    let closedSeq: number;
    const recover = guard.recoverEmpty;
    this.openErrorSheet({
      title: recover ? '订阅尚不可用' : '订阅更新失败',
      message: recover ? '订阅已保存，尚无可切换的内容。' : '未能完成订阅更新。',
      detail: knownSyncFailure(reason) ? (recover ? '上次同步：' : '本次同步：') + syncFailureLabel(reason, detail) : undefined,
      ...(retry && downloadFailure(reason) ? { retryLabel: recover ? '重新同步' : '重试', onRetry: () => {
        // ErrorSheet closes itself synchronously before calling its captured action.
        if (closedSeq !== mobileNav.buildHistoryMeta(false).mobileNavSeq || mobileNav.sheet ||
            stack !== mobileNav.currentStack || session !== this.liveSessionEpoch || generation !== this.profileSelectionGeneration) return;
        return this.updateProfileSubscription(id, guard);
      } } : {}),
    });
    closedSeq = mobileNav.buildHistoryMeta(false).mobileNavSeq + 1;
  }

  async selectProfile(profileId: string, automatic = false): Promise<boolean> {
    const target = this.profiles.find(p => p.id === profileId);
    if (this.selectionInFlight || this.isUpdatingProfile(profileId) || !target || this.importBusy) return false;
    if (this.selectionUnconfirmed || this.subscriptionLocked(target)) {
      if (!automatic) this.reviewProfile(true);
      return false;
    }
    this.inlineStatusHint = null;
    if (this.demoMode) {
      this.profiles = this.profiles.map(p => ({ ...p, active: p.id === profileId }));
      mobileNav.closeSheet();
      this.showToast('已切换配置');
      return true;
    }
    const generation = ++this.profileSelectionGeneration;
    const inView = this.profileViewCurrent();
    const current = () => generation === this.profileSelectionGeneration && inView();
    const expectedActiveId = this.explicitActiveProfile?.id ?? null;
    const review = (uncertain: boolean) => {
      if (!automatic && current()) this.reviewProfile(uncertain);
      return false;
    };
    this.selectionInFlight = true;
    this.switchingProfileId = profileId;
    this.nodeSelectionSeq++;
    this.selectingNodeKey = null;
    let stage: 'read' | 'submit' | 'verify' = 'read';
    try {
      const { config, active, pending, hostGeneration } = await this.readProfile(profileId);
      if (pending || this.runtimeWriteLocked || subscriptionUnconfirmed(profileId)) return review(true);
      const row = this.profiles.find(p => p.id === profileId);
      if (!current() || !row || active !== expectedActiveId || active !== (this.explicitActiveProfile?.id ?? null) ||
          (automatic && active !== null) || (target.revision != null && target.revision !== config.revision) ||
          (row.revision != null && row.revision !== config.revision)) return review(false);
      if (!Number.isSafeInteger(hostGeneration)) return review(false);
      const guard = { expectedRevision: config.revision, expectedActiveId, expectedSelectionGeneration: hostGeneration };
      if (config.content == null && !config.managedSource) {
        if (automatic || active === profileId || !config.subscription?.lastError || !config.subscription.url) return review(false);
        this.acceptConfigReceipt(config, active);
        this.offerSync(profileId, { ...guard, expectedUrl: config.subscription.url, recoverEmpty: true }, config.subscription.lastErrorReason,
          downloadFailure(config.subscription.lastErrorReason), config.subscription.lastErrorDetail);
        return false;
      }
      if (automatic && config.content == null) return false;
      if (config.subscription?.routingState != null) {
        this.acceptConfigReceipt(config, active);
        if (!automatic) this.showToast(config.subscription.routingState === 'pending'
          ? '规则同步中，可在节点页预选节点' : '路由未就绪，请查看同步详情或重新同步', { tone: 'info' });
        return false;
      }
      stage = 'submit';
      const outcome = await this.activationRequest(profileId, config.revision, () => setActiveProxyConfig(profileId, guard));
      stage = 'verify';
      await this.verifySelection(config, outcome, guard);
      stage = 'read';
      await guiState.refreshNodeStateAfterConfigChange();
      if (automatic) await guiState.refreshAll();
      await this.refreshAll();
      if (!current() || this.explicitActiveProfile?.id !== profileId || this.explicitActiveProfile.revision !== config.revision) return review(false);
      if (!automatic) {
        mobileNav.closeSheet();
        this.showToast(outcome.status === 'not-submitted' ? '已选择，将在内核启动时应用' : '已切换配置');
      }
      return true;
    } catch (error) {
      const failure = error as { code?: string; details?: { reason?: unknown } } | null;
      if (stage === 'read' || (stage === 'submit' && (failure?.code === 'conflict' || failure?.code === 'not_found'))) return review(false);
      if (stage === 'submit' && (failure?.code === 'invalid_argument' || failure?.code === 'config_apply_failed')) {
        const failed = failure.code === 'config_apply_failed';
        if (!failed && failure.details?.reason !== 'switch_preflight') return review(false);
        if (!automatic && current()) this.openErrorSheet({ title: '切换配置失败',
          message: failed ? '配置已有内容，本次未能应用。' : '所选配置未通过内核校验。',
          detail: failed ? '本次切换：内核应用失败。' : '本次切换：预检失败，请检查配置或等待兼容更新。' });
        return false;
      }
      this.selectionUnconfirmed = true;
      recordSubscriptionError(profileId, { code: 'config_apply_uncertain' });
      return review(true);
    } finally {
      this.selectionInFlight = false;
      this.switchingProfileId = null;
    }
  }

  subscriptionLocked(profile: MobileProfileItem) {
    return Boolean(this.runtimeWriteLocked || profile.subscriptionPending || subscriptionUnconfirmed(profile.id));
  }

  async updateProfileSubscription(profileId: string, intent?: ProfileOperationGuard) {
    if (this.updatingProfileIds[profileId] || this.selectionInFlight || this.importBusy) return;
    if (this.selectionUnconfirmed) return this.reviewProfile(true);
    const profile = this.profiles.find((p) => p.id === profileId);
    if (!profile || this.subscriptionLocked(profile)) return;
    if (profile.kind !== 'subscription') {
      this.showToast('本地配置不支持远程更新');
      return;
    }
    if (DEV_DEMO_ALLOWED && this.demoMode) {
      if (profile.name === '自建落地') {
        this.openErrorSheet({
          title: '订阅更新失败',
          message: '无法从服务器获取配置，已保留上次成功的版本。',
          detail: '远端订阅服务器在 3 秒内没有响应，请稍后重试或检查网络连接。',
          onRetry: () => this.updateProfileSubscription(profileId),
        });
        return;
      }
      const now = Date.now();
      this.profiles = this.profiles.map((p) =>
        p.id === profileId ? { ...p, updatedAtMs: now, lastSyncAtMs: now } : p,
      );
      this.showToast('订阅已更新');
      return;
    }
    const progressKey = 'sub-update:' + subscriptionProgressRequestId();
    const requestId = subscriptionProgressRequestId();
    const generation = this.profileSelectionGeneration;
    const inView = this.profileViewCurrent();
    const current = () => inView() && generation === this.profileSelectionGeneration;
    const expectedActiveId = this.explicitActiveProfile?.id ?? null;
    const review = (unknown: boolean) => { if (current()) this.reviewProfile(unknown, true); };
    this.updatingProfileIds = { ...this.updatingProfileIds, [profileId]: true };
    let unlisten: (() => void) | null = null;
    let guard: ProfileOperationGuard | undefined;
    let source: string | undefined;
    let verifying = false;
    let completed = false;
    try {
      unlisten = await this.listenForImportProgress(requestId, progressKey, false, current);
      const { config, pending, active, hostGeneration } = await this.readProfile(profileId);
      if (pending || subscriptionUnconfirmed(profileId) || this.runtimeWriteLocked) return review(true);
      const row = this.profiles.find(p => p.id === profileId);
      const empty = config.content == null;
      if (!current() || !row || config.managedSource || !config.subscription?.url || active !== expectedActiveId ||
          active !== (this.explicitActiveProfile?.id ?? null) || (profile.revision != null && profile.revision !== config.revision) ||
          (row.revision != null && row.revision !== config.revision) ||
          !Number.isSafeInteger(hostGeneration) || (empty && active === profileId) ||
          (intent && intent.expectedSelectionGeneration !== hostGeneration) ||
          (intent && (intent.expectedActiveId !== active || intent.expectedRevision !== config.revision ||
            intent.expectedUrl !== config.subscription.url || Boolean(intent.recoverEmpty) !== empty ||
            !config.subscription.lastError || !downloadFailure(config.subscription.lastErrorReason)))) return review(false);
      source = config.subscription.url;
      if (empty && (!config.subscription.lastError?.trim() || !downloadFailure(config.subscription.lastErrorReason))) {
        this.offerSync(profileId, { expectedRevision: config.revision, expectedActiveId, expectedUrl: source,
          expectedSelectionGeneration: hostGeneration, recoverEmpty: true }, config.subscription.lastErrorReason, false, config.subscription.lastErrorDetail);
        return;
      }
      guard = { expectedRevision: config.revision, expectedActiveId, expectedSelectionGeneration: hostGeneration, expectedUrl: source,
        ...(empty && config.subscription.lastError && { recoverEmpty: true }) };
      // Only the active row can reserve an online refresh. A concurrent read
      // still rejects pending, but cannot adjudicate this request's result.
      const onlineCandidate = active === profileId;
      if (onlineCandidate) this.refreshCandidates.set(profileId, config.revision + 2);
      let result;
      try {
        result = await syncSubscriptionConfig(profileId, requestId, guard);
      } finally {
        if (onlineCandidate) {
          this.refreshCandidates.delete(profileId);
          this.profileReceiptEpoch++;
        }
      }
      verifying = true;
      const saved = result.config;
      const instance = await this.appliedInstance(profileId, result.applyOutcome);
      const after = await this.readProfile(profileId);
      const inventoryOnly = !onlineCandidate && result.applyOutcome === null;
      const validRow = (candidate: ProxyConfig) => candidate.id === profileId && !candidate.managedSource &&
        candidate.subscription?.url === source && hasSubscriptionNodes(candidate) &&
        (inventoryOnly && candidate.subscription?.routingState === 'blocked' ||
          (!candidate.subscription?.lastError && !candidate.subscription?.lastErrorReason));
      // A pending, inactive inventory can finish in the background before readback.
      const advanced = inventoryOnly && saved.subscription?.routingState === 'pending' && after.config.revision > saved.revision;
      if (after.pending || after.active !== active || after.hostGeneration !== hostGeneration ||
          (!advanced && after.config.revision !== saved.revision) || instance !== await this.appliedInstance(profileId, result.applyOutcome) ||
          !validRow(saved) || !validRow(after.config) || subscriptionUnconfirmed(profileId) ||
          (empty && (saved.revision <= config.revision || result.contentUpdated !== true))) throw { code: 'config_apply_uncertain' };
      guard = undefined;
      if (!this.profiles.some(p => p.id === profileId && (p.revision ?? 0) <= after.config.revision)) return;
      this.acceptConfigReceipt(after.config);
      const state = after.config.subscription?.routingState;
      if (state === 'pending') void this.ensureSubscriptionsLoaded(true);
      if (active === profileId) await this.refreshAll();
      if (!current()) return;
      completed = true;
      this.completeProgressToast(progressKey, state === 'pending' ? '节点已保存，规则同步中'
        : state != null ? '节点已保存，路由未就绪，请查看同步详情'
        : nodeWarningLabel(after.config.subscription?.nodeWarning) ? '订阅已更新，部分节点未导入'
        : empty ? '已同步，请手动切换' : '订阅更新成功');
    } catch (error) {
      const cause = error as { code?: string; details?: { reason?: unknown } } | null;
      if (verifying && guard) {
        recordSubscriptionError(profileId, { code: 'config_apply_uncertain' });
        return review(true);
      }
      if (!guard || cause?.code === 'conflict' || cause?.code === 'not_found') return review(false);
      const reason = cause?.details?.reason;
      const failed = cause?.code === 'config_apply_failed';
      const known = knownSyncFailure(reason);
      if (!isUnknownConfigApply(error) && (failed || known || cause?.code === 'failed' || cause?.code === 'invalid_argument')) {
        const after = await this.readProfile(profileId).catch(() => null);
        const latest = after?.config;
        if (after && latest?.subscription && !latest.managedSource && !after.pending && after.active === expectedActiveId &&
            after.hostGeneration === guard.expectedSelectionGeneration && latest.subscription.url === source &&
            latest.revision >= guard.expectedRevision &&
            !subscriptionUnconfirmed(profileId)) {
          if (failed && (expectedActiveId !== profileId || latest.revision !== guard.expectedRevision + 2 ||
              latest.subscription.lastErrorReason !== 'refresh_rollback' || !latest.subscription.lastError || latest.content == null)) {
            recordSubscriptionError(profileId, { code: 'config_apply_uncertain' });
            return review(true);
          }
          if (!this.profiles.some(p => p.id === profileId && (p.revision ?? 0) <= latest.revision)) return;
          this.acceptConfigReceipt(latest);
          if (!current()) return;
          const confirmedDownload = latest.revision === guard.expectedRevision + 1 && Boolean(latest.subscription.lastError) &&
            downloadFailure(reason) && reason === latest.subscription.lastErrorReason;
          if (failed) {
            this.openErrorSheet({ title: '订阅更新失败', message: syncFailureLabel('refresh_rollback') });
          } else if (guard.recoverEmpty && latest.content == null && latest.subscription.lastError) {
            this.offerSync(profileId, { ...guard, expectedRevision: latest.revision }, latest.subscription.lastErrorReason,
              confirmedDownload, latest.subscription.lastErrorDetail);
          } else if (!guard.recoverEmpty && latest.content != null) {
            const sameFailure = latest.revision === guard.expectedRevision + 1 && latest.subscription.lastError &&
              latest.subscription.lastErrorReason === reason;
            this.offerSync(profileId, { ...guard, expectedRevision: latest.revision }, reason,
              confirmedDownload, sameFailure ? latest.subscription.lastErrorDetail : undefined);
          } else review(false);
          return;
        }
      }
      recordSubscriptionError(profileId, { code: 'config_apply_uncertain' });
      review(true);
    } finally {
      unlisten?.();
      if (!completed) this.cancelProgressToast(progressKey);
      const next = { ...this.updatingProfileIds };
      delete next[profileId];
      this.updatingProfileIds = next;
    }
  }

  async updateSubscriptionOptions(
    id: string,
    options: UpdateSubscriptionOptionsInput,
  ): Promise<boolean> {
    this.lastActionError = null;
    const profile = this.profiles.find((p) => p.id === id);
    if (!profile) {
      this.lastActionError = '未找到目标配置';
      return false;
    }
    if (this.subscriptionLocked(profile)) {
      this.lastActionError = '应用结果尚未确认，请核对已保存配置和运行状态。';
      return false;
    }
    const trimmedName = options.name !== undefined ? options.name.trim() : profile.name;
    if (!trimmedName) {
      this.lastActionError = '配置名称不能为空';
      return false;
    }
    const trimmedUrl = options.url !== undefined ? options.url.trim() : undefined;
    if (profile.kind === 'subscription' && trimmedUrl !== undefined && !trimmedUrl) {
      this.lastActionError = '订阅链接不能为空';
      return false;
    }
    let normalizedWebsiteUrl: string | undefined;
    if (profile.kind === 'subscription' && options.websiteUrl !== undefined) {
      const websiteCheck = validateProfileWebsiteUrl(options.websiteUrl);
      if (!websiteCheck.ok) {
        this.lastActionError = websiteCheck.error;
        return false;
      }
      normalizedWebsiteUrl = websiteCheck.normalized;
    }

    const normalizedUserAgent =
      options.userAgent !== undefined ? options.userAgent.trim() || undefined : undefined;
    const explicitWebsiteUrl =
      options.websiteUrl !== undefined ? (normalizedWebsiteUrl ?? '') : undefined;
    const clearDecryptPassword = options.clearDecryptPassword === true;
    const nextDecryptPassword =
      !clearDecryptPassword &&
      typeof options.decryptPassword === 'string' &&
      options.decryptPassword.trim().length > 0
        ? options.decryptPassword
        : undefined;

    if (this.demoMode) {
      this.profiles = this.profiles.map((p) => {
        if (p.id !== id) return p;
        if (p.kind === 'subscription') {
          const nextProbe =
            typeof options.probeAfterUpdate === 'boolean'
              ? options.probeAfterUpdate
              : p.probeAfterUpdate;
          return {
            ...p,
            name: trimmedName,
            ...(trimmedUrl !== undefined ? { url: trimmedUrl } : {}),
            ...(options.userAgent !== undefined ? { userAgent: normalizedUserAgent } : {}),
            ...((trimmedUrl !== undefined && trimmedUrl !== p.url) ||
              (options.userAgent !== undefined && normalizedUserAgent !== p.userAgent)
              ? { cachedAgent: undefined, mainDownload: undefined } : {}),
            ...(typeof options.useProxy === 'boolean' ? { useProxy: options.useProxy } : {}),
            ...(options.websiteUrl !== undefined ? { websiteUrl: normalizedWebsiteUrl } : {}),
            ...(clearDecryptPassword
              ? { hasDecryptPassword: false }
              : nextDecryptPassword !== undefined
                ? { hasDecryptPassword: true }
                : {}),
            ...(nextProbe !== undefined ? { probeAfterUpdate: nextProbe } : {}),
            ...(typeof options.sendDeviceId === 'boolean'
              ? { sendDeviceId: options.sendDeviceId }
              : {}),
            ...(typeof options.preserveRules === 'boolean'
              ? { preserveRules: options.preserveRules }
              : {}),
            ...(options.dnsPreference !== undefined
              ? { dnsPreference: options.dnsPreference }
              : {}),
            ...(typeof options.fetchSiteIcon === 'boolean'
              ? {
                  fetchSiteIcon: options.fetchSiteIcon,
                  ...(options.fetchSiteIcon ? {} : { siteIconDataUrl: null }),
                }
              : {}),
          };
        }
        return {
          ...p,
          name: trimmedName,
          ...(typeof options.preserveRules === 'boolean'
            ? { preserveRules: options.preserveRules }
            : {}),
          ...(options.dnsPreference !== undefined
            ? { dnsPreference: options.dnsPreference }
            : {}),
        };
      });
      this.showToast('已保存配置修改');
      return true;
    }

    const current = this.profileViewCurrent();
    try {
      const { config: existing, pending } = await this.readProfile(profile.id);
      if (!current()) return false;
      if ((profile.revision != null && existing.revision !== profile.revision) || (profile.url && profile.url !== existing.subscription?.url)) {
        this.lastActionError = '配置已变化，请核对后重新编辑。';
        return false;
      }
      if (pending || this.selectionInFlight || this.subscriptionLocked(projectMobileProfile(existing, null))) {
        this.lastActionError = '应用结果尚未确认，请核对已保存配置和运行状态。';
        return false;
      }
      const subscription: SubscriptionOptionsPatch | undefined = existing.subscription ? {
        url: trimmedUrl,
        userAgent: options.userAgent === undefined ? undefined : normalizedUserAgent ?? null,
        useProxy: options.useProxy, websiteUrl: explicitWebsiteUrl,
        decryptPassword: nextDecryptPassword, clearDecryptPassword,
        probeAfterUpdate: options.probeAfterUpdate,
        sendDeviceId: options.sendDeviceId, fetchSiteIcon: options.fetchSiteIcon,
      } : undefined;
      const [saved] = await updateProxyConfig({
        id: existing.id, expectedRevision: existing.revision, name: trimmedName,
        subscription, preserveRules: options.preserveRules, dnsPreference: options.dnsPreference,
      });
      if (saved.id !== existing.id || !Number.isSafeInteger(saved.revision) || saved.revision <= existing.revision) {
        throw { code: 'config_apply_uncertain' };
      }
      this.acceptConfigReceipt(saved);
      if (current()) this.showToast('已保存配置修改');
      return true;
    } catch (err) {
      this.lastActionError = recordSubscriptionError(id, err) ?? '保存配置修改失败，请核对配置及来源。';
      return false;
    }
  }

  createProfileRemovalGateway(): RemovalGateway {
    if (!this.demoMode) {
      const locked = (id: string) => this.runtimeWriteLocked || subscriptionUnconfirmed(id) ||
        this.isUpdatingProfile(id) || this.importBusy || this.profiles.some(p => p.id === id && p.subscriptionPending);
      return {
        preview: async id => {
          const preview = await profileRemovalGateway.preview(id).catch(() => { throw { code: 'conflict' }; });
          return { ...preview, pending: preview.pending || this.selectionInFlight || locked(id),
            replacements: preview.replacements.map(row => locked(row.id) ? { ...row, reason: '应用结果尚未确认' } : row) };
        },
        commit: async input => {
          if (this.selectionInFlight || locked(input.targetId) ||
              (input.action.kind === 'replace' && locked(input.action.replacementId))) throw { code: 'conflict' };
          this.selectionInFlight = true;
          this.profileSelectionGeneration++;
          try {
            const target = input.action.kind === 'replace' ? input.action.replacementId : input.targetId;
            const result = await this.activationRequest(target, undefined, () => profileRemovalGateway.commit(input));
            if (!removalConfirmed(input, result)) throw { code: 'config_apply_uncertain' };
            await this.refreshAll();
            return result;
          } catch (error) {
            const code = (error as { code?: string } | null)?.code;
            if (['conflict', 'not_found', 'invalid_argument', 'permission_denied', 'forbidden', 'unsupported', 'mode_restricted', 'config_apply_failed'].includes(code ?? '')) {
              throw { code: 'conflict' };
            }
            this.selectionUnconfirmed = true;
            throw { code: 'config_apply_uncertain' };
          } finally {
            this.selectionInFlight = false;
          }
        },
        reconcile: id => profileRemovalGateway.reconcile(id).catch(() => { throw { code: 'config_apply_uncertain' }; }),
      };
    }
    return {
      preview: async (id: string): Promise<RemovalPreview> => {
        const target = this.profiles.find((p) => p.id === id);
        if (!target) {
          throw { code: 'not_found', message: '未找到目标配置，可能已被移除' };
        }
        return {
          targetId: target.id,
          targetName: target.name,
          targetVersion: String(target.updatedAtMs ?? 1),
          active: target.active,
          sourceType: target.kind === 'subscription' ? 'subscription' : 'local',
          guard: `demo-guard:${target.id}:${target.updatedAtMs ?? 1}`,
          subscriptions: target.subscriptionId
            ? [{ id: target.subscriptionId, name: target.name }]
            : [],
          replacements: this.profiles
            .filter((p) => p.id !== target.id)
            .map((p) => ({ id: p.id, name: p.name, reason: null })),
          runtime: {
            state: this.isConnected ? 'running' : 'offline',
            coreInstanceId: this.isConnected ? 'demo-core' : null,
            configRevision: '1',
            managedPid: null,
          },
          blockedReason: null,
          pending: false,
          overrideCount: 0,
        };
      },
      commit: async (input): Promise<RemovalResult> => {
        const target = this.profiles.find((p) => p.id === input.targetId);
        if (!target) {
          throw { code: 'not_found', message: '未找到目标配置，可能已被移除' };
        }
        if (input.action.kind === 'replace') {
          const replacementId = input.action.replacementId;
          this.profiles = this.profiles
            .filter((p) => p.id !== input.targetId)
            .map((p) => ({ ...p, active: p.id === replacementId }));
          return {
            status: 'confirmed',
            message: `已切换配置并删除「${target.name}」`,
            removedId: target.id,
            replacementId,
            runtimeStopped: false,
          };
        }
        if (input.action.kind === 'stop') {
          this.demoConnState = 'disconnected';
          this.profiles = this.profiles.filter((p) => p.id !== input.targetId);
          return {
            status: 'confirmed',
            message: `已停止代理并删除「${target.name}」`,
            removedId: target.id,
            replacementId: null,
            runtimeStopped: true,
          };
        }
        this.profiles = this.profiles.filter((p) => p.id !== input.targetId);
        return {
          status: 'confirmed',
          message: `已删除配置「${target.name}」`,
          removedId: target.id,
          replacementId: null,
          runtimeStopped: false,
        };
      },
      reconcile: async (id: string): Promise<RemovalResult> => {
        const stillPresent = this.profiles.some((p) => p.id === id);
        return stillPresent
          ? {
              status: 'not_deleted',
              message: '目标配置仍在列表中，尚未删除',
              removedId: null,
              replacementId: null,
              runtimeStopped: false,
            }
          : {
              status: 'confirmed',
              message: '已确认配置已删除',
              removedId: id,
              replacementId: null,
              runtimeStopped: false,
            };
      },
    };
  }

  async finalizeProfileRemoval(result: RemovalResult): Promise<void> {
    const current = this.profileViewCurrent();
    if (!this.demoMode) {
      if (result.runtimeStopped) {
        await guiState.refreshConnectionStatus().catch(() => {});
      }
    }
    if (!current()) return;
    mobileNav.dismissSheetAndBack('profile-detail');
    this.showToast('已删除配置');
  }

  async deleteProfile(profileId: string, action?: RemovalAction): Promise<boolean> {
    this.lastActionError = null;
    const target = this.profiles.find((p) => p.id === profileId);
    if (!target || this.subscriptionLocked(target)) return false;
    const gateway = this.createProfileRemovalGateway();
    try {
      const preview = await gateway.preview(profileId);
      if (preview.blockedReason) {
        this.lastActionError = preview.blockedReason;
        this.showToast(preview.blockedReason);
        return false;
      }
      const resolvedAction: RemovalAction =
        action ??
        (!preview.active
          ? { kind: 'inactive' }
          : { kind: 'stop' });
      if (
        preview.active &&
        preview.runtime.state === 'platform_unknown' &&
        resolvedAction.kind === 'stop'
      ) {
        const msg = '当前配置正在使用中，请先切换到其他配置后再删除。';
        this.lastActionError = msg;
        this.showToast(msg);
        return false;
      }
      const result = await gateway.commit({
        targetId: preview.targetId,
        guard: preview.guard,
        action: resolvedAction,
      });
      if (result.status !== 'confirmed' || result.removedId !== preview.targetId) {
        const msg = '删除结果未确认，请重新核对配置状态';
        this.lastActionError = msg;
        this.showToast(msg);
        return false;
      }
      await this.finalizeProfileRemoval(result);
      return true;
    } catch (err) {
      const detail = this.runtimeWriteLocked ? '结果未确认，请核对配置。' : '未能删除所选配置，请稍后重试。';
      this.lastActionError = detail;
      this.openErrorSheet({
        title: '删除配置失败',
        message: '未能删除所选配置，请稍后重试。',
        detail,
      });
      return false;
    }
  }

  private async runImport(action: (current: () => boolean, owner: object) => Promise<boolean>) {
    if (this.importBusy || this.selectionInFlight) return false;
    if (this.runtimeWriteLocked) return this.rejectImport(() => true, '上一次配置切换尚未确认，请核对已保存配置和运行状态。');
    this.importBusy = true;
    const seq = ++this.importSeq;
    const sheet = mobileNav.sheet;
    const route = mobileNav.currentRoute;
    const tab = mobileNav.activeTab;
    const viewEpoch = this.importViewEpoch;
    const current = () => this.importSeq === seq && this.importViewEpoch === viewEpoch && mobileNav.activeTab === tab &&
      mobileNav.sheet === sheet && mobileNav.currentRoute?.key === route?.key;
    this.importError = null;
    this.importErrorTitle = undefined;
    this.importErrorDetail = undefined;
    this.importRetryable = false;
    this.lastActionError = null;
    try {
      const ok = await action(current, sheet ?? route ?? this);
      if (ok && current()) {
        try { mobileNav.finishImport(); }
        catch { this.showToast('已保存，请返回配置列表核对', { tone: 'info' }); }
      }
      return ok;
    } catch {
      return this.rejectImport(current, '无法完成导入，请核对配置列表。');
    } finally {
      if (this.importSeq === seq) {
        this.activeImportStageLabel = null;
        this.importBusy = false;
      }
    }
  }

  private rejectImport(current: () => boolean, message: string, title?: string, retry?: () => Promise<boolean>, detail?: string) {
    if (current()) {
      this.importError = message;
      this.importErrorDetail = detail;
      this.importRetryable = Boolean(detail && retry);
      this.lastActionError = message;
      if (mobileNav.sheet?.kind === 'profile-add' || (mobileNav.currentRoute?.page === 'import-qr' && !detail)) return false;
      if (title) {
        this.openErrorSheet({ title, message, detail, onRetry: retry });
        return false;
      }
    }
    this.showToast(message, { tone: 'error' });
    return false;
  }

  private rejectUnconfirmedSubscription(current: () => boolean, message: string) {
    const title = '订阅导入结果未确认';
    if (current()) this.importErrorTitle = title;
    return this.rejectImport(current, message, title);
  }

  importSubscriptionLink(url: string, name?: string, options?: ImportSubscriptionOptions): Promise<boolean> {
    const draft = options && { ...options };
    const generation = this.profileSelectionGeneration;
    return this.runImport((current, owner) => this.submitSubscription(current, owner, generation, url, name, draft));
  }

  private async submitSubscription(
    current: () => boolean,
    owner: object,
    selectionGeneration: number,
    url: string,
    name?: string,
    options?: ImportSubscriptionOptions,
  ): Promise<boolean> {
    if (options?.websiteUrl !== undefined) {
      const websiteCheck = validateProfileWebsiteUrl(options.websiteUrl);
      if (!websiteCheck.ok) return this.rejectImport(current, websiteCheck.error);
    }
    const urlCheck = validateSubscriptionHttpUrl(url);
    if (!urlCheck.ok) return this.rejectImport(current, urlCheck.error);
    const cleanUrl = urlCheck.normalized;
    if (this.uncertainImportUrls.has(cleanUrl)) {
      return this.rejectUnconfirmedSubscription(current, '上一次应用结果尚未确认。请刷新核对，不要重复提交。');
    }
    let attempts = this.importAttempts.get(owner);
    if (!attempts) {
      attempts = new Map();
      this.importAttempts.set(owner, attempts);
    }
    const attempt = attempts.get(cleanUrl);
    if (attempt?.blocked) return this.rejectImport(current, attempt.blocked, '导入订阅失败', undefined, attempt.detail);
    const reusedSubscriptionId = attempt?.id;
    if (options?.existingSubscriptionId && options.existingSubscriptionId !== reusedSubscriptionId) {
      return this.rejectImport(current, '待重试配置已变化，请核对已保存配置。');
    }
    let expectedActiveId: string | null = null;
    let hostGeneration: number | undefined;
    const ownsIntent = () => current() && selectionGeneration === this.profileSelectionGeneration &&
      !this.selectionInFlight && !this.runtimeWriteLocked;
    if (!(DEV_DEMO_ALLOWED && this.demoMode)) {
      const settings = await getAppConfig().catch(() => null);
      if (settings?.pendingProxyConfigActivation) this.selectionUnconfirmed = true;
      if (!settings || settings.pendingProxyConfigActivation) {
        return this.rejectImport(current, settings
          ? '上一次配置切换尚未确认。请关闭窗口并刷新核对运行状态。'
          : '无法核对客户端保存状态，没有提交订阅导入。');
      }
      expectedActiveId = settings.activeProxyConfigId;
      hostGeneration = settings.selectionGeneration;
      if (!ownsIntent() || !Number.isSafeInteger(hostGeneration) || (expectedActiveId !== null && !expectedActiveId) ||
          (reusedSubscriptionId && attempt?.hostGeneration !== hostGeneration) ||
          (reusedSubscriptionId && (attempt?.active !== expectedActiveId || attempt.generation !== selectionGeneration))) {
        return this.rejectImport(current, '待重试配置已变化，请核对已保存配置。');
      }
    }
    const payload = buildSubscriptionImportPayload(cleanUrl, name, {
      ...options, existingSubscriptionId: reusedSubscriptionId,
    });
    if (!payload.url) return this.rejectImport(current, '请输入有效的订阅链接');
    if (this.demoMode) {
      const autoUpdateHours =
        payload.updateIntervalSecs !== undefined
          ? Math.max(1, Math.round(payload.updateIntervalSecs / 3600))
          : options && 'updateIntervalSecs' in options
            ? undefined
            : 6;
      const created: MobileProfileItem = {
        id: `demo-sub-${Date.now()}`,
        name: payload.name,
        kind: 'subscription',
        url: payload.url,
        nodeCount: 16,
        autoUpdateHours,
        userAgent: payload.userAgent,
        useProxy: payload.useProxy,
        websiteUrl: payload.websiteUrl,
        probeAfterUpdate: payload.probeAfterUpdate,
        sendDeviceId: payload.sendDeviceId,
        preserveRules: payload.preserveRules,
        dnsPreference: payload.dnsPreference,
        fetchSiteIcon: payload.fetchSiteIcon,
        createdAtMs: Date.now(),
        updatedAtMs: Date.now(),
        lastSyncAtMs: Date.now(),
        active: true,
      };
      this.profiles = [created, ...this.profiles.map((p) => ({ ...p, active: false }))];
      this.showToast('已导入并应用配置');
      return true;
    }
    const requestId = subscriptionProgressRequestId();
    let savedId = reusedSubscriptionId;
    let savedRevision: number | undefined;
    let hasContent = false;
    let placeholder = false;
    let savedReason: unknown;
    let savedDetail: unknown;
    let savedDownload: string | undefined;
    let syncRevision: number | undefined;
    let staleRetry = false;
    const progressKey = 'sub-import:' + this.importSeq;
    let unlisten: UnlistenFn | null = null;
    let progressToastTimer: ReturnType<typeof setTimeout> | null = null;
    const clearProgressToastTimer = () => {
      if (progressToastTimer !== null) {
        clearTimeout(progressToastTimer);
        progressToastTimer = null;
      }
    };
    try {
      this.activeImportStageLabel = '正在加载配置文件…';
      // Defer initial progress toast by 150ms so immediate validation/precondition rejections
      // (e.g. useProxy=true while proxy core is stopped) never flash the toast on/off for 1 frame.
      if (this.toast?.justCompleted) {
        this.beginProgressToast(progressKey, this.activeImportStageLabel, null, 'fetching_config');
      } else {
        progressToastTimer = setTimeout(() => {
          progressToastTimer = null;
          if (this.activeImportStageLabel && this.toast?.persistentKey !== progressKey) {
            this.beginProgressToast(progressKey, this.activeImportStageLabel, null, 'fetching_config');
          }
        }, 150);
      }
      unlisten = await this.listenForImportProgress(requestId, progressKey, true);
      if (!ownsIntent()) return false;
      const { id: pendingId, name: displayName, preserveRules, dnsPreference, ...subscription } = payload;
      const result = pendingId
        ? await (async () => {
            staleRetry = true;
            const before = await this.readProfile(pendingId);
            const original = before.config;
            if (!ownsIntent() || before.hostGeneration !== hostGeneration || before.pending || before.active !== expectedActiveId || before.active === pendingId ||
                original.revision !== attempt?.revision || subscriptionUnconfirmed(pendingId) || original.managedSource ||
                original.content != null || original.subscription?.url !== cleanUrl || !original.subscription.lastError ||
                !downloadFailure(original.subscription.lastErrorReason)) throw { code: 'conflict' };
            const [updated, applied] = await updateProxyConfig({
              id: pendingId, expectedRevision: original.revision, name: displayName,
              subscription: {
                ...subscription,
                updateIntervalSecs: subscription.updateIntervalSecs ?? 0,
                // A cleared form field must reset the saved option. Entry points
                // without that field omit it and leave the host value untouched.
                ...(options && 'userAgent' in options && !subscription.userAgent ? { userAgent: null } : {}),
                ...(options && 'websiteUrl' in options && !subscription.websiteUrl ? { websiteUrl: '' } : {}),
              },
              preserveRules, dnsPreference,
            });
            if (applied !== null || updated.id !== pendingId || updated.revision !== original.revision + 1 ||
                updated.subscription?.url !== cleanUrl || updated.managedSource || updated.content != null ||
                updated.subscription.pendingApply) throw { code: 'conflict' };
            const check = await this.readProfile(pendingId);
            if (!ownsIntent() || check.hostGeneration !== hostGeneration || check.pending || check.active !== expectedActiveId || check.config.revision !== updated.revision ||
                check.config.subscription?.url !== cleanUrl || check.config.managedSource || check.config.content != null ||
                subscriptionUnconfirmed(pendingId)) throw { code: 'conflict' };
            this.acceptConfigReceipt(check.config);
            staleRetry = false;
            syncRevision = updated.revision;
            const synced = await syncSubscriptionConfig(pendingId, requestId, {
              expectedActiveId, expectedSelectionGeneration: hostGeneration, expectedUrl: cleanUrl, expectedRevision: updated.revision,
            });
            if (synced.config.id !== pendingId || synced.config.revision !== updated.revision + 1 || !synced.contentUpdated) {
              throw { code: 'config_apply_uncertain' };
            }
            return synced;
          })()
        : await addSubscriptionConfig({
            ...subscription, name: displayName, preserveRules, dnsPreference, activate: false,
          }, requestId);
      const saved = result.config;
      if (!saved?.id || saved.id === expectedActiveId || !Number.isSafeInteger(saved.revision) || saved.revision < 1 ||
          saved.managedSource || saved.subscription?.url !== cleanUrl ||
          result.applyOutcome !== null || result.contentUpdated !== (saved.content != null) || !Number.isSafeInteger(result.ruleSetsUpdated) ||
          result.ruleSetsUpdated < 0 || (saved.content == null && result.ruleSetsUpdated !== 0)) {
        throw { code: 'config_apply_uncertain' };
      }
      savedId = saved.id;
      savedRevision = saved.revision;
      hasContent = result.contentUpdated === true && hasSubscriptionNodes(saved);
      this.acceptConfigReceipt(saved);
      if (!hasContent) {
        if (this.subscriptionLocked(projectMobileProfile(saved, null))) throw { code: 'config_apply_uncertain' };
        if (saved.content == null && saved.subscription.lastError?.trim()) {
          savedReason = saved.subscription.lastErrorReason;
          savedDetail = saved.subscription.lastErrorDetail;
          savedDownload = mainDownloadLabel(saved.subscription.lastMainDownload);
        }
        placeholder = downloadFailure(savedReason);
        throw { code: 'failed' };
      }
      attempts.delete(cleanUrl);
      const state = saved.subscription.routingState;
      if (state === 'pending') void this.ensureSubscriptionsLoaded(true);
      let message = state === 'pending' ? '节点已导入，规则同步中'
        : state != null || saved.subscription.lastError || saved.subscription.lastErrorReason
          ? '节点已导入，请查看同步详情' : nodeWarningLabel(saved.subscription.nodeWarning) ? '配置已导入，部分节点未导入' : '配置添加成功';
      if (state == null && !saved.subscription.lastError && !saved.subscription.lastErrorReason &&
          expectedActiveId === null && ownsIntent() && !this.subscriptionLocked(projectMobileProfile(saved, null))) {
        const check = await this.readProfile(saved.id);
        if (check.pending || check.hostGeneration !== hostGeneration || check.active !== expectedActiveId || check.config.revision !== saved.revision ||
            check.config.subscription?.url !== cleanUrl || check.config.managedSource || !hasSubscriptionNodes(check.config) ||
            check.config.subscription.routingState != null || check.config.subscription.lastError ||
            check.config.subscription.lastErrorReason || subscriptionUnconfirmed(saved.id)) {
          throw { code: 'conflict' };
        }
        if (ownsIntent() && shouldAutoActivateImportedSubscription({ targetProxyConfigId: saved.id,
          profiles: this.profiles, isConnected: this.isConnected })) {
          clearProgressToastTimer();
          this.activeImportStageLabel = '正在应用配置…';
          this.updateProgressToast(progressKey, this.activeImportStageLabel, 95, 'applying_config');
          const chosen = await this.selectImportedProfile(saved, {
            expectedActiveId, expectedSelectionGeneration: hostGeneration, expectedRevision: saved.revision, expectedUrl: cleanUrl,
          }, ownsIntent);
          if (chosen) await this.refreshAll();
          else message = '节点已导入，请手动选择配置';
        }
      }
      clearProgressToastTimer();
      this.completeProgressToast(progressKey, message);
      return true;
    } catch (err) {
      clearProgressToastTimer();
      if (hasContent) {
        attempts.delete(cleanUrl);
        if (savedId && isUnknownConfigApply(err)) recordSubscriptionError(savedId, err);
        this.completeProgressToast(progressKey, '节点已导入，配置应用未确认，请核对运行状态');
        return true;
      }
      this.cancelProgressToast(progressKey);
      const failure = configWriteFailure(err);
      const conflict = err as { code?: string; details?: { reason?: unknown } } | null;
      if (conflict?.code === 'conflict' && conflict.details?.reason === 'subscription_duplicate') {
        const message = '此来源已有订阅或正在同步，请返回配置列表核对，需要时在原配置重新同步。';
        attempts.set(cleanUrl, { blocked: message });
        return this.rejectImport(current, message, '订阅已存在');
      }
      savedId = failure.savedId ?? savedId;
      const unknown = isUnknownConfigApply(err);
      const reason = conflict?.details?.reason;
      const rejectedSync = !unknown && !staleRetry && (conflict?.code === 'failed' || conflict?.code === 'download' ||
        conflict?.code === 'invalid_argument') && knownSyncFailure(reason);
      // A rejected refresh has no success receipt. Only its own recorded failure
      // can authorize another retry on the same empty subscription.
      if (rejectedSync && reusedSubscriptionId && savedId === reusedSubscriptionId && syncRevision !== undefined) {
        const after = await this.readProfile(savedId).catch(() => null);
        const latest = after?.config;
        if (after && latest && ownsIntent() && !after.pending && after.active === expectedActiveId &&
            after.hostGeneration === hostGeneration && !subscriptionUnconfirmed(savedId) && !latest.managedSource &&
            latest.revision === syncRevision + 1 && latest.content == null && latest.subscription?.url === cleanUrl &&
            latest.subscription.lastError?.trim() && latest.subscription.lastErrorReason === reason) {
          this.acceptConfigReceipt(latest);
          savedRevision = latest.revision;
          savedReason = reason;
          savedDetail = latest.subscription.lastErrorDetail;
          savedDownload = mainDownloadLabel(latest.subscription.lastMainDownload);
          placeholder = downloadFailure(reason);
        } else staleRetry = true;
      }
      const syncReason = savedReason ?? (rejectedSync && failure.stage === 'sync' ? reason : undefined);
      // Only the submitted row (or its guarded readback) supplies diagnostics.
      // Never substitute the active subscription's error or a progress stage.
      const detail = unknown || staleRetry ? undefined
        : savedId && failure.stage === 'memory' ? '保存后读取配置失败，尚未确认同步结果。'
        : savedId && knownSyncFailure(syncReason) ? [syncFailureLabel(syncReason, savedDetail), savedDownload].filter(Boolean).join(' ')
        : rejectedSync && !savedId ? syncFailureLabel(reason) : undefined;
      const retryable = !unknown && !staleRetry && (placeholder || (!savedId && failure.rejectedBeforeSave && !rejectedSync));
      let message: string;
      if (unknown) {
        this.uncertainImportUrls.add(cleanUrl);
        if (savedId) recordSubscriptionError(savedId, err);
        message = savedId ? '订阅已保存，应用结果未确认，请核对运行状态。'
          : '订阅结果尚未确认，请核对已保存配置和运行状态。';
      } else if (staleRetry) {
        message = '待重试配置已变化，请核对已保存配置。';
      } else if (detail && ruleFailureLabel(syncReason)) {
        message = '订阅已保存，必要规则集同步失败，尚无可切换的内容。';
      } else if (placeholder) {
        message = '订阅已保存，下载或校验失败，可重试下载。';
      } else if (failure.stage === 'activate') {
        message = '订阅已保存，未能确认配置选择，请从配置列表核对并选择。';
      } else if (savedId) {
        message = failure.stage === 'memory' ? '订阅已保存，读取失败，请刷新核对已有配置。'
          : '订阅已保存，更新失败，请核对已有配置。';
      } else {
        message = retryable ? '订阅校验失败，请检查输入后重试。' : '保存结果未确认，请先核对配置列表。';
      }
      if (!retryable && !savedId) this.uncertainImportUrls.add(cleanUrl);
      if (!retryable || savedId) attempts.set(cleanUrl, { id: savedId, revision: savedRevision, active: expectedActiveId,
        generation: selectionGeneration, hostGeneration, blocked: retryable ? undefined : message, detail });
      // The command receipt can be lost, and file permissions are set after COMMIT.
      const code = conflict?.code;
      if (!retryable && !savedId && (unknown || !code || code === 'timeout' || code === 'result_unknown' || code === 'io_error')) {
        return this.rejectUnconfirmedSubscription(current, message);
      }
      const retry = retryable ? () => {
        if (!current()) return Promise.resolve(false);
        return this.runImport(next => this.submitSubscription(next, owner, selectionGeneration, url, name, options));
      } : undefined;
      return this.rejectImport(current, message, '导入订阅失败', retry, detail);
    } finally {
      clearProgressToastTimer();
      unlisten?.();
    }
  }

  private async submitLocal(
    current: () => boolean, name: string, content: string | null, options?: ImportLocalConfigOptions,
  ): Promise<boolean> {
    if (content === '') return this.rejectImport(current, '配置内容不能为空');
    const displayName = name;
    const shouldActivate = content !== null || !this.isConnected;
    const preserveRules =
      typeof options?.preserveRules === 'boolean' ? options.preserveRules : undefined;
    const dnsPreference =
      options?.dnsPreference;

    if (this.demoMode && content !== null) {
      const created: MobileProfileItem = {
        id: `demo-file-${Date.now()}`,
        name: displayName,
        kind: 'local',
        nodeCount: 12,
        preserveRules,
        dnsPreference,
        createdAtMs: Date.now(),
        updatedAtMs: Date.now(),
        active: true,
      };
      this.profiles = [created, ...this.profiles.map((p) => ({ ...p, active: false }))];
      this.showToast('已导入本地配置');
      return true;
    }
    if (this.demoMode) {
      const created: MobileProfileItem = {
        id: `demo-local-${Date.now()}`,
        name: displayName,
        kind: 'local',
        nodeCount: 0,
        preserveRules,
        dnsPreference,
        createdAtMs: Date.now(),
        updatedAtMs: Date.now(),
        active: shouldActivate,
      };
      this.profiles = shouldActivate
        ? [created, ...this.profiles.map((p) => ({ ...p, active: false }))]
        : [...this.profiles, created];
      if (shouldActivate) {
        this.showToast('已创建本地配置');
      } else {
        this.showToast('已创建空配置，可在配置页切换启用');
      }
      return true;
    }
    // Keep only a session fingerprint, never the imported document, after a lost receipt.
    const generation = this.profileSelectionGeneration;
    const bytes = new TextEncoder().encode(JSON.stringify([name, content]));
    const digest = await crypto.subtle.digest('SHA-256', bytes);
    const key = new Uint8Array(digest).join('-');
    const blocked = this.blockedLocalImports.get(key);
    if (blocked) return this.rejectImport(current, blocked);
    const settings = await getAppConfig().catch(() => null);
    if (settings?.pendingProxyConfigActivation) this.selectionUnconfirmed = true;
    const ownsIntent = () => current() && generation === this.profileSelectionGeneration &&
      !this.runtimeWriteLocked && !this.selectionInFlight;
    if (!ownsIntent() || !settings || settings.selectionGeneration == null ||
        !Number.isSafeInteger(settings.selectionGeneration) || settings.selectionGeneration < 0 ||
        (settings.activeProxyConfigId !== null && !settings.activeProxyConfigId?.trim())) {
      return this.rejectImport(current, '无法确认当前配置状态，请先刷新核对。');
    }
    const progressKey = 'local-import:' + this.importSeq;
    let savedId: string | undefined;
    let savedNodes = false;
    try {
      if (content !== null) {
        this.activeImportStageLabel = '正在加载配置文件…';
        this.beginProgressToast(progressKey, this.activeImportStageLabel, 32, 'fetching_config');
      }
      const common = {
        name, activate: false, preserveRules,
        ...(dnsPreference !== undefined ? { dnsPreference } : {}),
      };
      const [saved, outcome] = content !== null
        ? await importProxyConfig({ ...common, content })
        : await createProxyConfig({
            ...common,
            content: {
              inbounds: [],
              outbounds: [{ tag: 'direct', protocol: { type: 'direct' } }],
              route: { rules: [], final: { type: 'direct' } },
            },
          });
      savedId = saved?.id;
      if (!savedId || savedId === settings.activeProxyConfigId || !Number.isSafeInteger(saved.revision) || saved.revision < 1 ||
          saved.content == null || saved.managedSource || saved.subscription || outcome !== null) {
        throw { code: 'config_apply_uncertain' };
      }
      savedNodes = content !== null && (countProfileProxyNodes(saved.content) ?? 0) > 0;
      if (content !== null && !savedNodes) throw { code: 'invalid_argument' };
      this.acceptConfigReceipt(saved);
      if (shouldActivate && settings.activeProxyConfigId === null) {
        if (!ownsIntent()) {
          this.cancelProgressToast(progressKey);
          if (!current()) return true;
          throw { code: 'conflict' };
        }
        const selected = await this.selectImportedProfile(saved, {
          expectedRevision: saved.revision, expectedActiveId: settings.activeProxyConfigId,
          expectedSelectionGeneration: settings.selectionGeneration,
        }, ownsIntent);
        if (!selected) throw { code: 'conflict' };
        await this.refreshAll();
      }
      if (content !== null) this.completeProgressToast(progressKey, '配置添加成功');
      else if (shouldActivate && settings.activeProxyConfigId === null) this.showToast('已创建本地配置');
      else this.showToast('已创建空配置，可在配置页切换启用');
      return true;
    } catch (err) {
      this.cancelProgressToast(progressKey);
      const failure = configWriteFailure(err);
      savedId = failure.savedId ?? savedId;
      const unknown = isUnknownConfigApply(err);
      if (unknown && savedId) recordSubscriptionError(savedId, { code: 'config_apply_uncertain' });
      if (savedNodes) {
        this.completeProgressToast(progressKey, '节点已导入，配置应用未确认，请核对运行状态');
        return true;
      }
      const retryable = !unknown && !savedId && failure.rejectedBeforeSave;
      const message = retryable ? '配置校验失败，请检查输入后重试。'
        : !savedId ? '保存结果未确认，请核对配置列表。'
        : unknown ? '配置已保存，运行结果未确认，请刷新核对。'
        : shouldActivate && !failure.stage ? '配置已保存，选择失败，请核对已有配置。'
        : '配置已保存，读取失败，请刷新核对。';
      if (!retryable) this.blockedLocalImports.set(key, message);
      const retry = retryable ? () => current()
        ? this.runImport(next => this.submitLocal(next, name, content, options))
        : Promise.resolve(false) : undefined;
      return this.rejectImport(current, message, content === null ? '创建本地配置失败' : '导入文件失败', retry);
    }
  }

  importLocalConfig(content: string, name?: string, options?: ImportLocalConfigOptions): Promise<boolean> {
    const displayName = (name ?? '本地配置').replace(/\.(yaml|yml|json|txt)$/i, '').trim() || '本地配置';
    return this.runImport(current => this.submitLocal(current, displayName, content.trim(), { ...options }));
  }

  createEmptyLocalProfile(name: string, options?: ImportLocalConfigOptions): Promise<boolean> {
    return this.runImport(current => this.submitLocal(current, name.trim() || '新建本地配置', null, { ...options }));
  }

  async updateProfileAutoUpdate(id: string, hours: number): Promise<boolean> {
    const profile = this.profiles.find((p) => p.id === id);
    if (!profile || this.selectionInFlight || this.runtimeWriteLocked || profile.subscriptionPending || subscriptionUnconfirmed(id)) return false;
    const normalizedHours = Number.isFinite(hours) && hours > 0 ? Math.round(hours) : 0;
    const label = normalizedHours > 0 ? `自动更新已设为每 ${normalizedHours} 小时` : '已关闭自动更新';

    if (this.demoMode) {
      this.profiles = this.profiles.map((p) =>
        p.id === id ? { ...p, autoUpdateHours: normalizedHours > 0 ? normalizedHours : undefined } : p,
      );
      this.showToast(label);
      return true;
    }
    if (profile.kind !== 'subscription') {
      this.showToast('本地配置不支持自动更新');
      return false;
    }
    try {
      const existing = await getProxyConfig(profile.id);
      if (this.runtimeWriteLocked || this.selectionInFlight || existing.subscription?.pendingApply ||
          existing.subscription?.lastErrorReason === 'unknown' || existing.id !== id ||
          (profile.revision != null && existing.revision !== profile.revision)) return false;
      const [saved] = await updateProxyConfig({
        id: existing.id, expectedRevision: existing.revision,
        subscription: { updateIntervalSecs: normalizedHours * 3600 },
      });
      this.acceptConfigReceipt(saved);
      this.showToast(label);
      return true;
    } catch {
      this.showToast('更新自动刷新间隔失败');
      return false;
    }
  }

  async selectNodeInGroup(groupName: string, nodeTag: string): Promise<boolean> {
    if (this.selectingNodeKey !== null) return false;
    const group = this.groups.find((g) => g.name === groupName);
    if (group && isAutomaticPolicyGroupKind(group.kind)) {
      this.showToast('自动策略组不支持手动切换节点', { tone: 'info' });
      return false;
    }
    if (this.demoMode) {
      this.activeGroupName = groupName;
      if (this.groups.length === 0) {
        this.selectedFlatNodeTag = nodeTag;
      } else {
        this.groups = this.groups.map((g) => (g.name === groupName ? { ...g, selected: nodeTag } : g));
      }
      this.showToast('已切换到节点');
      return true;
    }
    const opKey = `${groupName}::${nodeTag}`;
    const selectionSeq = ++this.nodeSelectionSeq;
    const profileGeneration = this.profileSelectionGeneration;
    const activeProfileId = this.explicitActiveProfile?.id ?? null;
    const staleSelection = () => selectionSeq !== this.nodeSelectionSeq
      || profileGeneration !== this.profileSelectionGeneration
      || (this.explicitActiveProfile?.id ?? null) !== activeProfileId;
    this.selectingNodeKey = opKey;
    try {
      if (this.groups.length === 0) {
        await this.preselectFlatNode(nodeTag);
        return false; // No policy was applied.
      }
      // Bind the displayed projection before any asynchronous profile read.
      const scope = this.projectedPolicyScope;
      // A runtime read may still describe the previous content after a save
      // without reload. Require the direct member in the saved group too.
      const allowsTarget = (groups: typeof guiState.policyGroups) => {
        const matches = groups.filter(g => g.name === groupName);
        const group = matches[0];
        return matches.length === 1 && samePolicyScope(group.scope, scope)
          && /^(select|selector)$/i.test(group.kind ?? '')
          && group.outbounds.filter(member => member.tag === nodeTag).length === 1;
      };
      const stillCurrent = () => !!scope?.profileId && this.explicitActiveProfile?.id === scope.profileId
        && samePolicyScope(scope, this.projectedPolicyScope) && samePolicyScope(scope, this.probeHistoryScope)
        && allowsTarget(guiState.configPolicyGroups)
        && (!guiState.policyGroups.length || allowsTarget(guiState.policyGroups))
        && this.groups.some(g => g.name === groupName && !isAutomaticPolicyGroupKind(g.kind) && g.members.includes(nodeTag));
      if (!scope || !stillCurrent() || !(await this.ensureActiveProfile()) || !stillCurrent()) {
        if (!staleSelection()) this.showToast('当前配置未确认，请刷新后重选', { tone: 'error' });
        return false;
      }
      const res = await guiSelectPolicy(groupName, nodeTag, scope);
      if (res?.accepted !== true || res.selected !== nodeTag || !stillCurrent()) {
        if (!staleSelection()) this.showToast(
          '切换节点未确认，请检查内核状态',
          { tone: 'error' },
        );
        return false;
      }
      const effectiveTag = res.selected;
      this.activeGroupName = groupName;
      if (this.groups.length === 0) {
        this.selectedFlatNodeTag = effectiveTag;
      } else {
        this.groups = this.groups.map((g) =>
          g.name === groupName ? { ...g, selected: effectiveTag } : g,
        );
      }
      this.showToast('已切换到节点');
      await Promise.allSettled([guiState.refreshAll(), this.refreshAll()]);
      return true;
    } catch {
      if (!staleSelection()) this.showToast('切换节点未确认，请检查内核状态', {
        tone: 'error',
      });
      return false;
    } finally {
      if (this.nodeSelectionSeq === selectionSeq) {
        this.selectingNodeKey = null;
      }
    }
  }

  isNodeProbing(tag: string): boolean {
    return this.probe.running && this.pendingProbeTagSet.has(tag);
  }

  isGroupProbing(groupName: string): boolean {
    return this.groupProbeProgress(groupName) !== null;
  }

  groupProbeProgress(groupName: string) {
    if (!this.isProbeBusy || (this.probe.scopeGroupName !== null && this.probe.scopeGroupName !== groupName)) return null;
    let targets = this.probeTargetsByGroup.get(groupName);
    if (!targets) {
      targets = resolveNodeProbeTargets({ groupName, groups: this.groups, nodes: this.nodes });
      this.probeTargetsByGroup.set(groupName, targets);
    }
    let total = 0;
    let done = 0;
    for (const tag of targets) {
      const status = this.probe.statusByTag[tag];
      if (status === 'done') done++;
      else if (status !== 'waiting' && status !== 'running') continue;
      total++;
    }
    return done < total ? { done, total } : null;
  }

  resolveGroupSelectedNode(
    group: MobilePolicyGroup | undefined,
    visited = new Set<string>(),
  ): MobileNodeItem | undefined {
    if (!group || visited.has(group.name)) return undefined;
    visited.add(group.name);
    if (!group.selected) return undefined;
    const direct = this.nodes.find((node) => node.tag === group.selected);
    if (direct) return direct;
    const nested = this.groups.find((g) => g.name === group.selected);
    if (nested) return this.resolveGroupSelectedNode(nested, visited);
    return undefined;
  }

  private stampProbedGroupsLastProbeAt(members: string[], scopeGroupName: string | null) {
    const probedSet = new Set(members);
    const nowMs = Date.now();
    this.groups = this.groups.map((g) => {
      if (!scopeGroupName) {
        return { ...g, lastProbeAtMs: nowMs };
      }
      if (g.name === scopeGroupName) {
        return { ...g, lastProbeAtMs: nowMs };
      }
      const groupTargets = resolveNodeProbeTargets({
        groupName: g.name,
        groups: this.groups,
        nodes: this.nodes,
      });
      if (groupTargets.some((tag) => probedSet.has(tag))) {
        return { ...g, lastProbeAtMs: nowMs };
      }
      return g;
    });
  }

  private applyRealProbeSnapshot(
    job: ProbeJobSnapshot,
    members: string[],
    runSeq: number,
    scopeGroupName: string | null,
    completedTags: Set<string>,
    hasNetworkFailure: boolean,
  ) {
    if (this.probeRunSeq !== runSeq) return;

    const resultsByTag = new Map(job.results.map((r) => [r.targetTag, r]));
    const nextStatus: Record<string, 'waiting' | 'running' | 'done'> = {};
    const pendingTags: string[] = [];
    let runningMarked = 0;

    for (const tag of members) {
      if (completedTags.has(tag)) {
        nextStatus[tag] = 'done';
      } else {
        pendingTags.push(tag);
        if (job.state === 'running' && runningMarked < 8) {
          nextStatus[tag] = 'running';
          runningMarked += 1;
        } else {
          nextStatus[tag] = 'waiting';
        }
      }
    }

    if (resultsByTag.size > 0 && job.scope.profileId === this.activeProfile?.id
      && sameProbeConfiguration(job.scope, this.probeHistoryScope)
      && job.state !== 'invalidated_by_config_change' && job.state !== 'invalidated_by_core_restart') {
      this.nodes = this.nodes.map((node) => {
        const res = resultsByTag.get(node.tag);
        if (!res) return node;
        if (
          res.reachable &&
          typeof res.latencyMs === 'number' &&
          Number.isFinite(res.latencyMs) &&
          res.latencyMs >= 0
        ) {
          const rounded = Math.round(res.latencyMs);
          const nextHistory = [...node.latencyHistory, rounded].slice(-12);
          this.manualProbeObservations.set(node.tag, {
            delayMs: rounded,
            alive: true,
            probeErrorKind: null,
            observedAtMs: res.observedAtUnixMs,
          });
          return {
            ...node,
            delayMs: rounded,
            alive: true,
            probeErrorKind: null,
            latencyHistory: nextHistory,
          };
        }
        const errorKind = classifyProbeFailure(res.message);
        this.manualProbeObservations.set(node.tag, {
          delayMs: -1,
          alive: false,
          probeErrorKind: errorKind,
          observedAtMs: res.observedAtUnixMs,
        });
        return {
          ...node,
          delayMs: -1,
          alive: false,
          probeErrorKind: errorKind,
        };
      });
    }

    const done = Math.min(members.length, Math.max(job.completed ?? 0, completedTags.size));

    if (job.state === 'running') {
      this.probe = {
        ...this.probe,
        running: true,
        aborted: false,
        terminalState: null,
        activeJobId: job.id,
        done,
        pendingTags,
        statusByTag: nextStatus,
      };
      return;
    }

    // Terminal probe job state
    this.probeTargetsByGroup.clear();
    if (this.probeVisibilityCleanup != null) {
      this.probeVisibilityCleanup();
      this.probeVisibilityCleanup = null;
    }
    if (this.probeTerminalEventCleanup != null) {
      this.probeTerminalEventCleanup();
      this.probeTerminalEventCleanup = null;
    }
    if (this.probeTimer != null) {
      this.probeTimer.stop();
      this.probeTimer = null;
    }
    const isInvalidated =
      job.state === 'invalidated_by_config_change' ||
      job.state === 'invalidated_by_core_restart';
    const isAborted = job.state === 'cancelled' || isInvalidated;
    const terminalState: MobileProbeTerminalState =
      job.state === 'completed'
        ? 'completed'
        : job.state === 'partially_failed'
          ? 'partially_failed'
          : job.state === 'failed'
            ? 'failed'
            : job.state === 'timed_out'
              ? 'timed_out'
              : isInvalidated
                ? 'invalidated'
                : 'aborted';
    this.probe = {
      ...this.probe,
      running: false,
      aborted: isAborted,
      terminalState,
      activeJobId: null,
      done,
      pendingTags: [],
      statusByTag: {},
    };

    const reachableCount = job.succeeded ?? 0;
    if (job.state === 'completed' || job.state === 'partially_failed') {
      this.stampProbedGroupsLastProbeAt(members, scopeGroupName);
      this.completeProgressToast(
        'node-probe',
        reachableCount > 0
          ? `测速完成 · ${reachableCount}/${members.length} 可用`
          : '测速完成 · 全部超时',
      );
    } else if (job.state === 'timed_out') {
      this.showToast('节点延迟测速已超时', { tone: 'error' });
    } else if (job.state === 'failed') {
      this.stampProbedGroupsLastProbeAt(members, scopeGroupName);
      if (done >= members.length && hasNetworkFailure) {
        this.completeProgressToast(
          'node-probe',
          '测速完成 · 全部超时',
        );
      } else {
        this.showToast('节点延迟测速未成功', { tone: 'error' });
      }
    } else if (isInvalidated) {
      this.showToast('配置或内核变更，测速已中断', { tone: 'off' });
    }

    void guiState
      .refreshPolicyGroups()
      .then(async () => {
        await this.ensureProbeHistoryHydrated(this.activeProfile?.id ?? null);
        this.syncNodesFromGuiState();
      })
      .catch((err) => {
        if (import.meta.env.DEV) {
          console.debug('[mobile-v2] refreshPolicyGroups failed', err instanceof Error ? err.name : 'unknown');
        }
      });
  }

  startNodeProbe(groupName?: string, targetTags?: string[]) {
    if (this.nodePreview && mobileNav.activeTab === 'nodes') {
      this.showToast('预选不测速，请返回当前配置', { tone: 'info' });
      return;
    }
    if (this.isProbeBusy) return;
    this.inlineStatusHint = null;
    const scopeGroupName = groupName ?? null;
    const targetGroup = groupName ?? this.groups[0]?.name ?? '自动选择';
    const members = resolveNodeProbeTargets({
      groupName,
      targetTags,
      groups: this.groups,
      nodes: this.nodes,
    });
    if (members.length === 0) {
      this.showToast('当前分组暂无可测速节点', { tone: 'off' });
      return;
    }

    this.stopNodeProbe(false, false);
    // The launch button owns progress until the result toast, including admission.
    this.cancelProgressToast('node-probe');
    const runSeq = ++this.probeRunSeq;
    const statusByTag: Record<string, 'waiting' | 'running' | 'done'> = {};
    for (let i = 0; i < members.length; i += 1) {
      statusByTag[members[i]] = i < 8 ? 'running' : 'waiting';
    }

    const begin = () => {
      this.probe = {
        running: true,
        aborted: false,
        terminalState: null,
        groupName: targetGroup,
        scopeGroupName,
        done: 0,
        total: members.length,
        activeJobId: null,
        pendingTags: [...members],
        statusByTag,
      };
    };

    if (!this.demoMode) {
      const profileId = this.activeProfile?.id ?? null;
      const scope = this.probeHistoryScope;
      const current = () => profileId === (this.activeProfile?.id ?? null)
        && sameProbeConfiguration(scope, this.probeHistoryScope);
      this.probe = { ...this.probe, scopeGroupName, statusByTag, done: 0, total: members.length };
      this.probeAdmissionPending = true;
      void startProbeJob({ kind: 'outbound', targetTags: members })
        .then((job) => {
          if (this.probeRunSeq !== runSeq) {
            void cancelProbeJob(job.id).catch(() => {});
            return;
          }
          this.probeAdmissionPending = false;
          begin();
          let since = 0;
          const completedTags = new Set<string>();
          let hasNetworkFailure = false;
          const apply = (snapshot: ProbeJobSnapshot) => {
            if (this.probeRunSeq !== runSeq) return;
            if (!current() || snapshot.id !== job.id || !samePolicyScope(snapshot.scope, job.scope)
              || snapshot.scope.profileId !== profileId || (scope && !sameProbeConfiguration(scope, snapshot.scope))) {
              this.stopNodeProbe(false, true);
              if (snapshot === job) void cancelProbeJob(job.id).catch(() => {});
              return;
            }
            // The terminal event carries a full snapshot while cursor polls
            // carry deltas. Count each target once so both paths share one cursor.
            const freshResults = snapshot.results.filter((result) => !completedTags.has(result.targetTag));
            since += freshResults.length;
            for (const result of freshResults) {
              completedTags.add(result.targetTag);
              hasNetworkFailure ||= !result.reachable && classifyProbeFailure(result.message) !== 'failed';
            }
            this.applyRealProbeSnapshot(snapshot, members, runSeq, scopeGroupName, completedTags, hasNetworkFailure);
          };
          apply(job);
          if (job.state !== 'running' || this.probeRunSeq !== runSeq) return;

          // The host emits one terminal snapshot per job on every platform.
          // Use it as a fast path so the result is visible without waiting for
          // the next 500ms cursor poll; the poll remains the recovery path.
          void listen<ProbeJobSnapshot>('client-core:probe-job-updated', (event) => {
            if (this.probeRunSeq !== runSeq || !this.probe.running) return;
            const snapshot = event.payload;
            if (snapshot.id !== job.id || snapshot.state === 'running') return;
            apply(snapshot);
          }).then((off) => {
            if (this.probeRunSeq !== runSeq) { off(); return; }
            this.probeTerminalEventCleanup = () => { off(); this.probeTerminalEventCleanup = null; };
          }).catch(() => {});

          let inFlight = false;
          let consecutiveErrors = 0;
          const pollOnce = () => {
            if (this.probeRunSeq !== runSeq || !this.probe.running) return;
            if (!current()) {
              this.stopNodeProbe(false, true);
              return;
            }
            if (typeof document !== 'undefined' && document.visibilityState !== 'visible') return;
            if (inFlight) return;
            inFlight = true;
            void getProbeJob(job.id, since)
              .then((snapshot) => {
                consecutiveErrors = 0;
                if (!this.probe.running) return;
                if (snapshot.results.length > 0 || snapshot.state !== 'running') apply(snapshot);
              })
              .catch(() => {
                consecutiveErrors += 1;
                if (consecutiveErrors >= 3 && this.probeRunSeq === runSeq) {
                  this.stopNodeProbe(false, true);
                  this.showToast('获取测速进度失败', { tone: 'error' });
                }
              })
              .finally(() => {
                inFlight = false;
              });
          };
          this.probeTimer = createVisibilityPausedInterval(pollOnce, 500);
          if (typeof document !== 'undefined') {
            const onProbeVisibility = () => {
              this.probeTimer?.sync();
              if (document.visibilityState === 'visible') {
                pollOnce();
              }
            };
            document.addEventListener('visibilitychange', onProbeVisibility);
            this.probeVisibilityCleanup = () => {
              document.removeEventListener('visibilitychange', onProbeVisibility);
            };
          }
        })
        .catch((err) => {
          if (this.probeRunSeq !== runSeq) return;
          const errMessage = formatMobileErrorMessage(err, '当前内核不可用，无法执行测速');
          this.stopNodeProbe(false, true);
          this.showToast(errMessage, { tone: 'error' });
        });
      return;
    }

    begin();
    let cursor = 0;
    this.probeTimer = createVisibilityPausedInterval(() => {
      if (this.probeRunSeq !== runSeq || !this.probe.running) return;
      const doneTag = members[cursor];
      if (doneTag) {
        // Simulated probe: timed-out nodes recover (so the auto-hide filter can
        // be verified end-to-end), while failed/unreachable ones stay failed.
        this.nodes = this.nodes.map((node) => {
          if (node.tag !== doneTag) return node;
          if (node.probeErrorKind === 'unreachable' || node.probeErrorKind === 'failed') {
            return node;
          }
          const recovered = 64 + ((cursor * 17) % 140);
          return {
            ...node,
            delayMs: recovered,
            alive: true,
            probeErrorKind: null,
            latencyHistory: [...node.latencyHistory, recovered].slice(-12),
          };
        });
        const nextStatus = { ...this.probe.statusByTag, [doneTag]: 'done' as const };
        cursor += 1;
        if (members[cursor]) nextStatus[members[cursor]] = 'running';
        if (members[cursor + 1]) nextStatus[members[cursor + 1]] = 'running';
        const remainingPending = members.slice(cursor);
        this.probe = {
          ...this.probe,
          done: cursor,
          pendingTags: remainingPending,
          statusByTag: nextStatus,
        };
      }
      if (cursor >= members.length) {
        this.stopNodeProbe(false, false);
        this.stampProbedGroupsLastProbeAt(members, scopeGroupName);
        const reachableCount = members.filter((tag) => {
          const n = this.nodes.find((item) => item.tag === tag);
          return n && n.alive !== false && typeof n.delayMs === 'number' && n.delayMs > 0;
        }).length;
        this.completeProgressToast(
          'node-probe',
          reachableCount > 0
            ? `测速完成 · ${reachableCount}/${members.length} 可用`
            : '测速完成 · 全部超时',
        );
      }
    }, 320);
    if (typeof document !== 'undefined') {
      const onDemoProbeVisibility = () => {
        this.probeTimer?.sync();
      };
      document.addEventListener('visibilitychange', onDemoProbeVisibility);
      this.probeVisibilityCleanup = () => {
        document.removeEventListener('visibilitychange', onDemoProbeVisibility);
      };
    }
  }

  stopNodeProbe(notify = true, aborted?: boolean) {
    this.probeRunSeq += 1;
    this.probeAdmissionPending = false;
    this.probeTargetsByGroup.clear();
    if (this.probeVisibilityCleanup != null) {
      this.probeVisibilityCleanup();
      this.probeVisibilityCleanup = null;
    }
    if (this.probeTerminalEventCleanup != null) {
      this.probeTerminalEventCleanup();
      this.probeTerminalEventCleanup = null;
    }
    if (this.probeTimer != null) {
      this.probeTimer.stop();
      this.probeTimer = null;
    }
    if (this.probe.activeJobId != null) {
      void cancelProbeJob(this.probe.activeJobId).catch(() => {});
    }
    const wasRunning = this.probe.running;
    const prevDone = this.probe.done;
    const prevTotal = this.probe.total;
    const isAborted =
      aborted ?? (notify && wasRunning && prevDone < prevTotal);
    const terminalState: MobileProbeTerminalState | null = isAborted
      ? 'aborted'
      : wasRunning
        ? 'completed'
        : this.probe.terminalState;
    this.probe = {
      ...this.probe,
      running: false,
      aborted: isAborted,
      terminalState,
      activeJobId: null,
      pendingTags: [],
      statusByTag: {},
    };
    if (notify && wasRunning) {
      this.showToast(`已停止测速 (${prevDone}/${prevTotal})`, { tone: 'off' });
    }
  }

  private setDemoEditedSection(section: string, edited: boolean) {
    if (edited) {
      if (!this.demoEditedSections.includes(section)) {
        this.demoEditedSections = [...this.demoEditedSections, section];
      }
    } else {
      this.demoEditedSections = this.demoEditedSections.filter((item) => item !== section);
    }
  }

  async saveLocalProxySettings(input: {
    host?: string;
    port?: number | string;
  }): Promise<boolean> {
    this.lastActionError = null;
    const built = buildLocalProxyPartialPatch(input);
    if (!built.ok) {
      this.lastActionError = built.error;
      this.showToast(built.error);
      return false;
    }
    if (built.empty) {
      return true;
    }
    const prevHost = this.localProxyHost;
    const prevPort = this.mixedPort;
    if (this.demoMode) {
      if (built.patch.host !== undefined) this.localProxyHost = built.patch.host;
      if (built.patch.port !== undefined) this.mixedPort = built.patch.port;
      this.setDemoEditedSection('localProxy', true);
      this.showToast(
        `代理监听已保存为 ${formatLocalProxyEndpoint(this.localProxyHost, this.mixedPort)}`,
      );
      return true;
    }
    try {
      const snapshot = this.profileSettingsSnapshot ?? (await getProfileSettings());
      const next = await saveProfileSettings(snapshot, {
        localProxy: built.patch,
      });
      this.syncFromProfileSettings(next);
      const endpointLabel = formatLocalProxyEndpoint(this.localProxyHost, this.mixedPort);
      this.showToast(
        next.applied === false
          ? `代理监听已保存为 ${endpointLabel}，启动后生效`
          : `代理监听已应用为 ${endpointLabel}`,
      );
      return true;
    } catch (err) {
      this.localProxyHost = prevHost;
      this.mixedPort = prevPort;
      const msg = formatMobileErrorMessage(err, '保存代理端口配置失败');
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async saveMixedEndpoint(
    hostOrPatch: string | { host?: string; port?: number | string },
    port?: number | string,
  ): Promise<boolean> {
    if (typeof hostOrPatch === 'object' && hostOrPatch !== null) {
      return this.saveLocalProxySettings(hostOrPatch);
    }
    return this.saveLocalProxySettings({ host: hostOrPatch, port });
  }

  async restoreMixedEndpoint(): Promise<boolean> {
    this.lastActionError = null;
    if (this.demoMode) {
      this.localProxyHost = DEFAULT_LOCAL_PROXY_HOST;
      this.mixedPort = DEFAULT_LOCAL_PROXY_PORT;
      this.setDemoEditedSection('localProxy', false);
      this.showToast(this.hasActiveProfile ? '已恢复代理监听配置值' : '已恢复代理监听默认值');
      return true;
    }
    try {
      const snapshot = this.profileSettingsSnapshot ?? (await getProfileSettings());
      const next = await restoreProfileSettings(snapshot, 'localProxy');
      this.syncFromProfileSettings(next);
      this.showToast(this.hasActiveProfile ? '已恢复代理监听配置值' : '已恢复代理监听默认值');
      return true;
    } catch (err) {
      const msg = formatMobileErrorMessage(
        err,
        this.hasActiveProfile ? '恢复配置值失败' : '恢复默认值失败',
      );
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async saveUrlTestSettings(
    urlOrPatch: string | { url?: string; toleranceMs?: number | string },
    toleranceMs?: number | string,
  ): Promise<boolean> {
    this.lastActionError = null;
    const input =
      typeof urlOrPatch === 'object' && urlOrPatch !== null
        ? urlOrPatch
        : { url: urlOrPatch, toleranceMs };
    const built = buildUrlTestPartialPatch(input);
    if (!built.ok) {
      this.lastActionError = built.error;
      this.showToast(built.error);
      return false;
    }
    if (built.empty) {
      return true;
    }
    if (this.demoMode) {
      if (built.patch.url !== undefined) this.urlTestUrl = built.patch.url;
      if (built.patch.toleranceMs !== undefined) this.urlTestToleranceMs = built.patch.toleranceMs;
      this.setDemoEditedSection('urlTest', true);
      this.showToast('测速设置已保存');
      return true;
    }
    try {
      const snapshot = this.profileSettingsSnapshot ?? (await getProfileSettings());
      const next = await saveProfileSettings(snapshot, {
        urlTest: built.patch,
      });
      this.syncFromProfileSettings(next);
      this.showToast(next.applied === false ? '测速设置已保存，启动后生效' : '测速设置已应用');
      return true;
    } catch (err) {
      const msg = formatMobileErrorMessage(err, '保存测速设置失败');
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async restoreUrlTestSettings(): Promise<boolean> {
    this.lastActionError = null;
    if (this.demoMode) {
      this.urlTestUrl = DEFAULT_URL_TEST_URL;
      this.urlTestToleranceMs = DEFAULT_URL_TEST_TOLERANCE_MS;
      this.setDemoEditedSection('urlTest', false);
      this.showToast(this.hasActiveProfile ? '已恢复测速配置值' : '已恢复测速默认值');
      return true;
    }
    try {
      const snapshot = this.profileSettingsSnapshot ?? (await getProfileSettings());
      const next = await restoreProfileSettings(snapshot, 'urlTest');
      this.syncFromProfileSettings(next);
      this.showToast(this.hasActiveProfile ? '已恢复测速配置值' : '已恢复测速默认值');
      return true;
    } catch (err) {
      const msg = formatMobileErrorMessage(
        err,
        this.hasActiveProfile ? '恢复配置值失败' : '恢复默认值失败',
      );
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async setAutoConnectEnabled(enabled: boolean): Promise<boolean> {
    this.lastActionError = null;
    const prev = this.autoConnectEnabled;
    this.autoConnectEnabled = enabled;
    if (!this.demoMode) {
      try {
        const updated = await updateAppConfig({ startup: { autoConnect: enabled } });
        this.lastAppConfig = updated;
        this.autoConnectEnabled = Boolean(updated.startup?.autoConnect);
      } catch (err) {
        this.autoConnectEnabled = prev;
        const msg = formatMobileErrorMessage(err, '保存自动连接设置失败');
        this.lastActionError = msg;
        this.showToast(msg);
        return false;
      }
    }
    this.showToast(this.autoConnectEnabled ? '已开启启动后自动连接' : '已关闭启动后自动连接');
    return true;
  }

  private syncEffectiveDns(dns: AppDnsConfig | undefined, explicitDigest?: string | null) {
    const cloned = dns ? (JSON.parse(JSON.stringify(dns)) as AppDnsConfig) : undefined;
    this.dnsAppConfig = cloned;
    this.dnsLoadState = 'loaded';
    this.dnsLoadError = null;
    this.dnsEffectiveDigest =
      typeof explicitDigest === 'string' && explicitDigest.trim()
        ? explicitDigest.trim()
        : computeDnsSnapshotDigest(cloned);
    const view = readMobileDnsFromConfig(cloned);
    this.dnsMode = view.mode;
    this.remoteDns = view.defaultServer;
    this.directDns = view.directServer;
    this.nodeDns = view.nodeServer;
    this.dnsAddressFamily = view.addressFamily;
    this.dnsFakeIpExcludeDomains = [...view.fakeIpExcludeDomains];
  }

  async saveDnsSettings(
    input: MobileDnsDraftInput,
    options: { baseDns: AppDnsConfig; expectedDigest: string },
  ): Promise<boolean> {
    this.lastActionError = null;
    const callerBaseDns = options.baseDns;

    if (this.demoMode) {
      const built = buildMobileDnsDraft(callerBaseDns, input);
      if (!built.ok) {
        this.lastActionError = built.error;
        this.showToast(built.error);
        return false;
      }
      const nextAppDns: AppDnsConfig = {
        enabled: built.projected.enabled,
        config: built.projected.config,
        dnsHijack: built.projected.dnsHijack,
      };
      this.syncEffectiveDns(nextAppDns);
      this.showToast('DNS 设置已更新');
      return true;
    }

    if (this.dnsLoadState !== 'loaded') {
      const msg =
        this.dnsLoadError || '当前有效 DNS 配置尚未加载成功，请先重新加载后再保存';
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }

    const pre = validateDnsSavePreconditions({
      dnsLoadState: this.dnsLoadState,
      expectedDigest: options.expectedDigest,
      storeDigest: this.dnsEffectiveDigest,
      baseDns: callerBaseDns,
      dnsLoadError: this.dnsLoadError,
    });
    if (!pre.ok) {
      this.lastActionError = pre.error;
      this.showToast(pre.error);
      return false;
    }

    const built = buildMobileDnsDraft(pre.baseDns, input);
    if (!built.ok) {
      this.lastActionError = built.error;
      this.showToast(built.error);
      return false;
    }
    try {
      await guiApplyDnsConfig({
        config: built.projected.config,
        disabled: !built.projected.enabled,
        dnsHijack: built.projected.dnsHijack,
        expectedDigest: pre.expectedDigest,
      });
      const confirmed = await this.refreshEffectiveDns();
      if (!confirmed) {
        const msg = 'DNS 设置已保存，但回读未确认，请重新加载核对，勿重复保存';
        this.lastActionError = msg;
        this.showToast(msg, { tone: 'info' });
        return false;
      }
      if (confirmed.dns.enabled !== built.projected.enabled) {
        const status = confirmed.dns.enabled ? '仍启用' : '仍停用';
        const msg = `客户端 DNS 偏好已保存，但当前配置${status} DNS，请核对配置优先级`;
        this.lastActionError = msg;
        this.showToast(msg, { tone: 'info' });
        return false;
      }
      this.showToast('DNS 设置已更新');
      return true;
    } catch (err) {
      if (isDnsConflictError(err)) await this.refreshEffectiveDns();
      const msg = isDnsConflictError(err)
        ? 'DNS 配置已被其他页面修改，请确认最新配置后重新保存'
        : formatMobileErrorMessage(err, '保存 DNS 设置失败');
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async setIpv6Enabled(enabled: boolean) {
    if (this.savingIpv6) return;
    const prev = this.ipv6Enabled;
    this.ipv6Enabled = enabled;
    if (!this.demoMode) {
      this.savingIpv6 = true;
      try {
        const epoch = this.profileReceiptEpoch;
        const updated = await updateAppConfig({ systemProxy: { tun: { dualStack: enabled } } });
        this.syncFromAppConfig(updated, epoch);
      } catch {
        this.ipv6Enabled = prev;
        this.showToast('保存 IPv6 设置失败');
      } finally {
        this.savingIpv6 = false;
      }
    }
  }

  async setTunBypassLan(enabled: boolean) {
    if (this.savingTunBypassLan) return;
    const prev = this.tunBypassLan;
    this.tunBypassLan = enabled;
    if (!this.demoMode) {
      this.savingTunBypassLan = true;
      try {
        const snapshot = this.profileSettingsSnapshot ?? (await getProfileSettings().catch(() => null));
        const currentBypass = snapshot?.settings.bypass ?? (this.lastAppConfig ? projectSettings(this.lastAppConfig).settings.bypass : undefined);
        const nextBypass = mergeBypassLanRules(currentBypass, enabled);
        if (snapshot) {
          const next = await saveProfileSettings(snapshot, { bypass: nextBypass });
          this.syncFromProfileSettings(next);
        } else {
          const updated = await updateAppConfig({ systemProxy: { bypassRules: nextBypass.rules } });
          this.lastAppConfig = updated;
          this.tunBypassLan = readTunBypassLanFromConfig(projectSettings(updated).settings.bypass);
          this.tunCustomBypassRules = extractCustomBypassRules(projectSettings(updated).settings.bypass);
        }
      } catch {
        this.tunBypassLan = prev;
        this.showToast('保存绕过局域网设置失败');
      } finally {
        this.savingTunBypassLan = false;
      }
    }
  }

  async setTunSniffEnabled(enabled: boolean): Promise<boolean> {
    const prev = this.tunSniffEnabled;
    this.lastActionError = null;
    this.tunSniffEnabled = enabled;
    if (this.demoMode) {
      this.showToast(enabled ? '已开启流量嗅探' : '已关闭流量嗅探');
      return true;
    }
    try {
      const epoch = this.profileReceiptEpoch;
      const updated = await applyTunSettings({ sniff: enabled });
      this.syncFromAppConfig(updated, epoch);
      this.showToast(this.tunSniffEnabled ? '已开启流量嗅探' : '已关闭流量嗅探');
      return true;
    } catch (err) {
      this.tunSniffEnabled = prev;
      const msg = formatMobileErrorMessage(err, '保存流量嗅探设置失败');
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async setAutoStartEnabled(enabled: boolean): Promise<boolean> {
    this.lastActionError = null;
    if (!this.autoStartSupported) {
      this.autoStartEnabled = false;
      this.showToast('开机自启仅 Android 设备支持');
      return false;
    }
    if (this.autoStartBackgroundLaunchRestricted) {
      this.autoStartEnabled = false;
      const msg = 'Android 10+ 限制后台拉起界面，请使用系统自启动管理';
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
    const prev = this.autoStartEnabled;
    this.autoStartEnabled = enabled;
    try {
      const result = await setNativeAutoStartEnabled(enabled);
      this.autoStartEnabled = Boolean(result.enabled);
      this.showToast(this.autoStartEnabled ? '已开启开机自启' : '已关闭开机自启');
      return true;
    } catch (err) {
      this.autoStartEnabled = prev;
      const msg = formatMobileErrorMessage(err, '保存开机自启设置失败');
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async openBatteryOptimizationSettings(): Promise<boolean> {
    this.lastActionError = null;
    if (!this.batteryOptimizationSupported) {
      const msg = '当前设备不支持直接打开电池优化设置';
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
    try {
      const result = await openNativeBatteryOptimizationSettings();
      const extResult = result as typeof result & {
        target?: 'oem' | 'system_battery' | 'app_details';
      };
      this.lastBatterySettingsTarget = extResult.target ?? null;
      this.ignoringBatteryOptimizations = Boolean(result.ignoring);
      return Boolean(result.opened);
    } catch (err) {
      this.lastBatterySettingsTarget = null;
      const msg = formatMobileErrorMessage(err, '无法打开系统电池优化设置，请按下方步骤手动设置');
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async openOemBatterySettings(): Promise<boolean> {
    this.lastActionError = null;
    if (!this.oemBatterySettingsSupported) {
      const msg = '当前设备不支持厂商省电策略直达，请使用系统电池设置';
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
    try {
      const result = await openNativeOemBatterySettings();
      const extResult = result as typeof result & {
        target?: 'oem' | 'system_battery' | 'app_details';
      };
      this.lastBatterySettingsTarget = extResult.target ?? null;
      this.ignoringBatteryOptimizations = Boolean(result.ignoring);
      return Boolean(result.opened);
    } catch (err) {
      this.lastBatterySettingsTarget = null;
      const msg = formatMobileErrorMessage(err, '无法打开厂商省电策略页面，请按下方步骤手动设置');
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async openAutoStartSettings(): Promise<boolean> {
    this.lastActionError = null;
    if (!this.autoStartSupported) {
      const msg = '当前设备不支持系统自启动管理';
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
    try {
      const res = (await openNativeAutoStartSettings()) as { opened?: boolean; target?: string };
      if (res.opened) {
        if (res.target === 'oem') {
          this.showToast(`已打开 ${this.oemLabel ?? '系统'} 自启动管理`);
        } else if (res.target === 'app_details') {
          this.showToast('未检测到系统自启动直达页，已打开应用详情，请手动检查自启动权限');
        }
      }
      return Boolean(res.opened);
    } catch (err) {
      const msg = formatMobileErrorMessage(err, '无法打开系统自启动管理页面');
      this.lastActionError = msg;
      this.showToast(msg);
      return false;
    }
  }

  async requestNotificationPermissionOrOpenSettings(): Promise<MobilePermissionStatus> {
    this.lastActionError = null;
    const current = await checkRuntimePermission('notifications');
    this.notificationPermissionStatus = current.status;
    if (current.status === 'unsupported') {
      this.showToast('通知权限管理仅 Android 设备支持');
      return current.status;
    }
    if (current.status === 'granted' || current.status === 'permanently_denied') {
      try {
        await openAppSettings('notifications');
      } catch {
        this.showToast('无法打开系统通知设置，请在系统设置中手动调整');
      }
      return current.status;
    }
    const requested = await requestRuntimePermission('notifications');
    this.notificationPermissionStatus = requested.status;
    if (requested.status === 'granted') {
      this.showToast('已开启系统通知权限');
    } else if (requested.status === 'permanently_denied') {
      this.showToast('通知权限已被系统禁止，再次点击可前往系统设置开启');
    } else if (requested.status === 'denied') {
      this.showToast('通知权限被拒绝，不影响 VPN 正常使用');
    }
    return requested.status;
  }

  setNodeLayout(layout: NodeLayout) {
    this.nodeLayout = layout;
    if (browser) {
      try { localStorage.setItem(PREF_NODE_LAYOUT_KEY, layout); } catch {}
    }
  }

  setNodeSize(size: NodeSize) {
    this.nodeSize = size;
    if (browser) {
      try { localStorage.setItem(PREF_NODE_SIZE_KEY, size); } catch {}
    }
  }

  setNodeIconStyle(style: NodeIconStyle) {
    this.nodeIconStyle = style;
    if (browser) {
      try { localStorage.setItem(PREF_NODE_ICON_KEY, style); } catch {}
    }
  }

  setConnectionDogStyle(style: ConnectionDogStyle) {
    if (style !== 'yellow' && style !== 'black' && style !== 'brown' && style !== 'crab') return;
    this.connectionDogStyle = style;
    if (browser) {
      try { localStorage.setItem(PREF_CONNECTION_DOG_KEY, style); } catch {}
    }
  }

  async refreshAppBypassConfig(): Promise<void> {
    if (this.demoMode || !hasTauriBackend()) return;
    try {
      const seq = this.appBypassSaveSeq;
      const cfg = readAppBypassSelection((await getAppConfig()).systemProxy.tun);
      if (seq === this.appBypassSaveSeq && !this.appBypassSaving) {
        this.appBypassMode = cfg.mode;
        this.selectedBypassPackages = cfg.packages;
        if (this.tunEnabled && this.appBypassAppliedFingerprint === null) {
          this.appBypassAppliedFingerprint = computeAppBypassFingerprint(cfg.mode, cfg.packages);
        }
      }
    } catch {
      // Preserve last synced AppConfig snapshot on transient IPC failure.
    }
  }

  ensureInstalledAppsLoaded(): void {
    if (this.demoMode) return;
    if (this.installedAppsState !== 'idle') return;
    if (!hasTauriBackend()) return;
    void this.loadInstalledApps(false);
  }

  async loadInstalledApps(forceRefresh = false): Promise<void> {
    if (this.demoMode) {
      this.installedAppsState = 'loaded';
      this.installedAppsError = null;
      return;
    }
    if (!forceRefresh && this.installedAppsState === 'loaded' && this.installedApps.length > 0) {
      return;
    }
    if (!hasTauriBackend()) {
      this.installedApps = [];
      this.installedAppsState = 'unsupported';
      this.installedAppsError = '仅在 Android 设备上支持读取已安装应用列表';
      return;
    }
    this.installedAppsState = 'loading';
    this.installedAppsError = null;
    try {
      const apps = await listInstalledAndroidApps(forceRefresh);
      this.installedApps = apps;
      this.installedAppsState = 'loaded';
    } catch (err) {
      const info = getAppErrorInfo(err, '读取手机已安装应用列表失败，请重试');
      if (info.code === 'unsupported') {
        this.installedApps = [];
        this.installedAppsState = 'unsupported';
        this.installedAppsError = info.message || '仅在 Android 设备上支持读取已安装应用列表';
      } else {
        this.installedAppsState = 'error';
        this.installedAppsError = formatMobileErrorMessage(
          err,
          '读取手机已安装应用列表失败，请重试',
        );
      }
    }
  }

  private async persistAppBypassSelection(
    choice: AppBypassChoice,
    packages: string[],
    options?: { toastOnPendingTun?: boolean },
  ): Promise<void> {
    if (!this.demoMode && !hasTauriBackend()) {
      this.showToast('分应用代理需要宿主连接', { tone: 'error' });
      return;
    }
    const cleanPackages = normalizeAndroidPackages(packages);
    if (packages.length && !cleanPackages.length) {
      this.showToast('应用包名无效', { tone: 'error' });
      return;
    }
    this.emptyBypassChoice = choice;
    const mode = cleanPackages.length ? choice : 'all';
    this.appBypassMode = mode;
    this.selectedBypassPackages = cleanPackages;

    if (this.demoMode) {
      if (browser) {
        try {
          localStorage.setItem(DEMO_BYPASS_PREF, JSON.stringify({ appBypassMode: mode, appBypassPackages: cleanPackages }));
        } catch {}
      }
      if (options?.toastOnPendingTun && !this.tunEnabled) {
        this.showToast('已保存，开启 TUN 后生效', { tone: 'info' });
      }
      return;
    }

    const seq = ++this.appBypassSaveSeq;
    this.appBypassSaving = true;
    try {
      const result = await saveMobileAppBypassConfig(mode, cleanPackages, false);
      if (seq !== this.appBypassSaveSeq) return;
      this.appBypassMode = result.config.mode;
      this.selectedBypassPackages = result.config.packages;
      if (!result.tunRunning) {
        this.appBypassAppliedFingerprint = null;
        this.appBypassPendingApply = false;
        if (options?.toastOnPendingTun) {
          if (result.status === 'requires_selection') {
            this.showToast('请至少选择 1 个应用后生效', { tone: 'info' });
          } else {
            this.showToast('已保存，开启 TUN 后生效', { tone: 'info' });
          }
        }
      } else if (result.applied) {
        this.appBypassPendingApply = false;
        this.appBypassAppliedFingerprint = computeAppBypassFingerprint(
          result.config.mode,
          result.config.packages,
        );
        this.showToast('已应用分应用规则', { tone: 'success' });
      } else if (result.status === 'saved_pending_apply') {
        this.appBypassPendingApply = true;
      }
    } catch (err) {
      if (seq !== this.appBypassSaveSeq) return;
      this.showToast(formatMobileErrorMessage(err, '保存分应用代理配置失败'), {
        tone: 'error',
      });
    } finally {
      if (seq === this.appBypassSaveSeq) {
        this.appBypassSaving = false;
      }
    }
  }

  async setAppBypassChoice(choice: AppBypassChoice): Promise<void> {
    if (choice === this.appBypassChoice) return;
    if (!this.selectedBypassCount && this.appBypassMode === 'all') {
      this.emptyBypassChoice = choice;
      return;
    }
    await this.persistAppBypassSelection(choice, this.selectedBypassPackages, {
      toastOnPendingTun: true,
    });
  }

  async toggleBypassPackage(packageName: string): Promise<void> {
    const clean = packageName.trim();
    if (!clean) return;
    const exists = this.selectedBypassPackages.includes(clean);
    const next = exists
      ? this.selectedBypassPackages.filter((pkg) => pkg !== clean)
      : [...this.selectedBypassPackages, clean];
    await this.persistAppBypassSelection(this.appBypassChoice, next);
  }

  async clearSelectedBypassPackages(): Promise<void> {
    if (this.appBypassMode === 'all' && !this.selectedBypassCount) return;
    await this.persistAppBypassSelection(this.appBypassChoice, [], {
      toastOnPendingTun: !this.tunEnabled,
    });
  }

  async applyAppBypassRules(options?: { silentIfPendingTun?: boolean }): Promise<boolean> {
    if (this.appBypassApplying || (!this.demoMode && !hasTauriBackend())) return false;
    if (this.appBypassRequiresSelection) {
      this.showToast('「经过代理」模式请至少选择 1 个应用后生效', { tone: 'error' });
      return false;
    }
    if (this.demoMode || !hasTauriBackend()) {
      if (this.tunEnabled) {
        this.appBypassAppliedFingerprint = computeAppBypassFingerprint(
          this.appBypassMode,
          this.selectedBypassPackages,
        );
        this.showToast('已应用分应用规则', { tone: 'success' });
        return true;
      }
      if (!options?.silentIfPendingTun) {
        this.showToast('已保存，开启 TUN 后生效', { tone: 'info' });
      }
      return false;
    }

    this.appBypassApplying = true;
    try {
      const res = await saveMobileAppBypassConfig(this.appBypassMode, this.selectedBypassPackages, true);
      if (res.applied) {
        this.appBypassPendingApply = false;
        this.appBypassAppliedFingerprint = computeAppBypassFingerprint(
          res.config.mode,
          res.config.packages,
        );
        await Promise.allSettled([guiState.refreshTunStatus()]);
        this.showToast(res.message || '已应用分应用规则', { tone: 'success' });
        return true;
      }
      if (res.status === 'requires_selection') {
        this.showToast(res.message || '「经过代理」模式请至少选择 1 个应用后生效', {
          tone: 'error',
        });
        return false;
      }
      this.appBypassPendingApply = false;
      this.appBypassAppliedFingerprint = null;
      if (!options?.silentIfPendingTun) {
        this.showToast(res.message || '已保存，开启 TUN 后生效', { tone: 'info' });
      }
      return false;
    } catch (err) {
      this.showToast(formatMobileErrorMessage(err, '应用分应用规则失败'), {
        tone: 'error',
      });
      return false;
    } finally {
      this.appBypassApplying = false;
    }
  }

  setNodeSort(sort: NodeSortBy) {
    this.nodeSort = sort;
  }

  get devDemoEnabled(): boolean {
    return DEV_DEMO_ALLOWED && this.demoMode;
  }

  get isLiveBackend(): boolean {
    return !this.demoMode;
  }

  get clipboardSample(): string {
    return DEV_DEMO_ALLOWED && this.demoMode
      ? 'https://sub.example.net/s/alpha8921?token=secret9981'
      : '';
  }

  get importableFiles(): Array<{ name: string; meta: string }> {
    return DEV_DEMO_ALLOWED && this.demoMode
      ? [
          { name: 'get-gate-pro.yaml', meta: '128 KB · 今天' },
          { name: 'landing.yaml', meta: '36 KB · 昨天' },
          { name: 'backup.txt', meta: '18 KB · 3 天前' },
        ]
      : [];
  }

  setConnProtocolFilter(filter: ConnProtocolFilter) {
    this.connProtocolFilter = filter;
    mobileNav.closeSheet();
  }
}

export const mobileApp = new MobileV2AppStore();
