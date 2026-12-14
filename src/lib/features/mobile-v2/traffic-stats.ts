import type { MobileConnectionItem, MobileNodeItem } from './demo-data';
import type { TrafficSnapshot } from '$lib/features/traffic/types';
import { cleanNodeDisplayName } from '$lib/features/mobile-v2/helpers';
import {
  formatConnectionNodeLabel,
  formatOutboundGroupLabel,
  isDirectTag,
  resolveConnectionAppIdentity,
  resolveConnectionHops,
  type AppIconId,
  type StaticExitStageContext,
} from '$lib/features/mobile-v2/connections-stage';
import type { InstalledAndroidApp } from '$lib/services/mobile-app-bypass';
import type { NodeIconStyle } from './state.svelte';

export type TrafficStatsPeriod = 'today' | 'month' | 'three_months' | 'custom';
export type TrafficStatsDimension = 'node' | 'app' | 'rule';
export type TrafficDetailKind = 'node' | 'app' | 'rule';
export type TrafficRequestsMode = 'node-app' | 'app-node' | 'rule-node';

export interface TrafficPeriodOption {
  id: TrafficStatsPeriod;
  label: string;
  subtitle: string;
}

export const TRAFFIC_PERIOD_OPTIONS: readonly TrafficPeriodOption[] = [
  { id: 'today', label: '今日', subtitle: '今日累计' },
  { id: 'month', label: '本月', subtitle: '本月累计' },
  { id: 'three_months', label: '近3个月', subtitle: '近3个月累计' },
  { id: 'custom', label: '自定义时间', subtitle: '自定义累计' },
];

export interface TrafficPeriodTotals {
  period: TrafficStatsPeriod;
  label: string;
  subtitle: string;
  downloadBytes: number;
  uploadBytes: number;
  hasPeriodData: boolean;
}

export interface OutboundTrafficTotal {
  downloadBytes: number;
  uploadBytes: number;
}

export interface TrafficNodeDistributionItem {
  nodeKey: string;
  rawTag: string;
  displayName: string;
  downloadBytes: number;
  uploadBytes: number;
  totalBytes: number;
  sharePercent: number;
  shareLabel: string;
}

export interface TrafficAppDistributionItem {
  appKey: string;
  label: string;
  iconId: AppIconId | null;
  nativeIconUrl?: string | null;
  count: number;
  downloadBytes: number;
  uploadBytes: number;
  totalBytes: number;
  sharePercent: number;
  shareLabel: string;
  latestStartedAtUnixMs: number | null;
}

export interface TrafficRuleDistributionItem {
  ruleKey: string;
  label: string;
  count: number;
  downloadBytes: number;
  uploadBytes: number;
  totalBytes: number;
  sharePercent: number;
  shareLabel: string;
  latestStartedAtUnixMs: number | null;
}

export interface TrafficNodeBreakdownItem {
  nodeKey: string;
  rawTag: string;
  displayName: string;
  isDirect: boolean;
  count: number;
  downloadBytes: number;
  uploadBytes: number;
  totalBytes: number;
  sharePercent: number;
  shareLabel: string;
  latestStartedAtUnixMs: number | null;
}

export interface TrafficRuleIdentity {
  ruleKey: string;
  label: string;
}

export type TrafficRequestsFilter =
  | { mode: 'node-app' | 'app-node'; nodeKey: string; appKey: string }
  | { mode: 'rule-node'; nodeKey: string; ruleKey: string };

function stripFlagEmojis(text: string): string {
  return text
    .replace(/\p{Regional_Indicator}{2}/gu, '')
    .replace(/\s{2,}/g, ' ')
    .trim();
}

function safeNonNegativeBytes(value: number | undefined | null): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
}

function validTimestampMs(value: number | undefined | null): number | null {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : null;
}

export function isTrafficStatsPeriod(value: unknown): value is TrafficStatsPeriod {
  return (
    value === 'today' ||
    value === 'month' ||
    value === 'three_months' ||
    value === 'custom'
  );
}

export function isTrafficStatsDimension(value: unknown): value is TrafficStatsDimension {
  return value === 'node' || value === 'app' || value === 'rule';
}

export function getTrafficPeriodOption(period: TrafficStatsPeriod | string | undefined): TrafficPeriodOption {
  const matched = TRAFFIC_PERIOD_OPTIONS.find((opt) => opt.id === period);
  return matched ?? TRAFFIC_PERIOD_OPTIONS[0];
}

export function formatTrafficSharePercent(partBytes: number, totalBytes: number): number {
  if (!Number.isFinite(partBytes) || !Number.isFinite(totalBytes) || partBytes <= 0 || totalBytes <= 0) {
    return 0;
  }
  return Math.max(0, Math.min(100, (partBytes / totalBytes) * 100));
}

export function formatTrafficShareLabel(percent: number): string {
  const safe = Number.isFinite(percent) && percent > 0 ? Math.min(100, percent) : 0;
  return `${safe.toFixed(1)}%`;
}

/**
 * Normalize manual YYYY-MM-DD input from the system keyboard without interfering
 * with backspace or forcing a calendar widget.
 */
export function normalizeCustomDateInput(raw: string): string {
  const cleaned = raw.replace(/[/.]/g, '-').replace(/[^\d-]/g, '');
  if (!cleaned) return '';

  // Keep user-typed hyphens when already structured, capped to 4-2-2 segments.
  if (cleaned.includes('-')) {
    const parts = cleaned.split('-');
    const year = (parts[0] ?? '').slice(0, 4);
    if (parts.length === 1) return year;
    const month = (parts[1] ?? '').slice(0, 2);
    if (parts.length === 2) return `${year}-${month}`;
    const day = (parts[2] ?? '').slice(0, 2);
    return `${year}-${month}-${day}`;
  }

  // Smoothly hyphenate raw numeric keyboard input once the user types past year/month.
  const digits = cleaned.slice(0, 8);
  if (digits.length <= 4) return digits;
  if (digits.length <= 6) return `${digits.slice(0, 4)}-${digits.slice(4)}`;
  return `${digits.slice(0, 4)}-${digits.slice(4, 6)}-${digits.slice(6)}`;
}

export function isValidCustomDate(raw: string): boolean {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(raw.trim());
  if (!match) return false;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (year < 2000 || year > 2100 || month < 1 || month > 12 || day < 1 || day > 31) {
    return false;
  }
  const date = new Date(year, month - 1, day);
  return (
    date.getFullYear() === year &&
    date.getMonth() === month - 1 &&
    date.getDate() === day
  );
}

/**
 * Resolve period totals strictly from real client data.
 * Never fabricates monthly, 3-month, or custom historical totals or substitutes
 * another period's counters when historical records do not exist.
 */
export function resolvePeriodTrafficTotals(
  period: TrafficStatsPeriod,
  todayDownloadBytes: number,
  todayUploadBytes: number,
): TrafficPeriodTotals {
  const option = getTrafficPeriodOption(period);
  if (period === 'today') {
    return {
      period,
      label: option.label,
      subtitle: option.subtitle,
      downloadBytes: safeNonNegativeBytes(todayDownloadBytes),
      uploadBytes: safeNonNegativeBytes(todayUploadBytes),
      hasPeriodData: true,
    };
  }
  return {
    period,
    label: option.label,
    subtitle: option.subtitle,
    downloadBytes: 0,
    uploadBytes: 0,
    hasPeriodData: false,
  };
}

export function normalizeTrafficNodeKey(rawTag: string): string {
  const trimmed = (rawTag || '').trim();
  if (!trimmed) return 'direct';
  if (trimmed === 'direct') return 'direct';
  if (trimmed.startsWith('node:')) return trimmed.toLowerCase();
  if (isDirectTag(trimmed)) return 'direct';
  const clean = stripFlagEmojis(cleanNodeDisplayName(trimmed)).toLowerCase();
  return `node:${clean || trimmed.toLowerCase()}`;
}

function parseUnsignedCounterBytes(raw: string | null | undefined): number {
  if (typeof raw !== 'string') return 0;
  const trimmed = raw.trim();
  if (!/^(0|[1-9]\d*)$/.test(trimmed)) return 0;
  const parsed = Number(trimmed);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
}

/**
 * Extract real per-outbound cumulative download/upload byte totals from
 * `gui_traffic_page` (`traffic_observation_v1`) snapshots.
 * Reads strictly one authoritative plane (`flow`) and never sums across planes
 * or fabricates missing/null metrics.
 */
export function extractOutboundTrafficTotals(
  scopes: readonly TrafficSnapshot[],
): Record<string, OutboundTrafficTotal> {
  const result: Record<string, OutboundTrafficTotal> = {};
  for (const snapshot of scopes) {
    if (snapshot.scope.kind !== 'outbound') continue;
    const tag = snapshot.scope.tag.trim();
    if (!tag) continue;
    const flowPlane = snapshot.planes.find((p) => p.plane === 'flow');
    if (!flowPlane) continue;

    const available = new Set(flowPlane.available_metrics);
    const hasNamedDir = available.has('bytes_down') || available.has('bytes_up');
    const downKey = hasNamedDir ? 'bytes_down' : 'rx_bytes';
    const upKey = hasNamedDir ? 'bytes_up' : 'tx_bytes';

    const downloadBytes = available.has(downKey)
      ? parseUnsignedCounterBytes(flowPlane.counters[downKey])
      : 0;
    const uploadBytes = available.has(upKey)
      ? parseUnsignedCounterBytes(flowPlane.counters[upKey])
      : 0;

    if (downloadBytes === 0 && uploadBytes === 0) continue;
    result[tag] = { downloadBytes, uploadBytes };
  }
  return result;
}

export function resolveTrafficRuleIdentity(
  conn: Pick<MobileConnectionItem, 'outboundGroup' | 'isDirect'>,
): TrafficRuleIdentity {
  const label = formatOutboundGroupLabel(conn.outboundGroup, conn.isDirect);
  return {
    ruleKey: `rule-group:${label}`,
    label,
  };
}

/**
 * Check whether a connection passes through the target node as EITHER its exit
 * node OR any relay hop in its chained route.
 */
export function connectionPassesThroughNode(
  conn: Pick<MobileConnectionItem, 'outboundNode' | 'isDirect' | 'relayChain'>,
  targetNodeKey: string,
): boolean {
  const normalizedTarget = normalizeTrafficNodeKey(targetNodeKey);
  const hops = resolveConnectionHops(conn).hops;
  for (const hop of hops) {
    if (normalizeTrafficNodeKey(hop) === normalizedTarget) {
      return true;
    }
  }
  return false;
}

export function buildNodeTrafficDistribution(
  nodes: readonly MobileNodeItem[],
  period: TrafficStatsPeriod,
  nodeIconStyle: NodeIconStyle = 'letter',
  staticExit?: StaticExitStageContext | null,
): TrafficNodeDistributionItem[] {
  // No persisted monthly / 3-month / custom per-node history exists yet.
  // Never substitute today or session bytes for those periods.
  if (period !== 'today') return [];

  interface MutableNodeBucket {
    nodeKey: string;
    rawTag: string;
    displayName: string;
    downloadBytes: number;
    uploadBytes: number;
  }

  const buckets = new Map<string, MutableNodeBucket>();
  for (const node of nodes) {
    const down = safeNonNegativeBytes(node.todayDownloadBytes);
    const up = safeNonNegativeBytes(node.todayUploadBytes);
    if (down + up <= 0) continue;
    const nodeKey = normalizeTrafficNodeKey(node.tag);
    const existing = buckets.get(nodeKey);
    if (existing) {
      existing.downloadBytes += down;
      existing.uploadBytes += up;
    } else {
      buckets.set(nodeKey, {
        nodeKey,
        rawTag: node.tag,
        displayName: formatConnectionNodeLabel(node.tag, nodeIconStyle, staticExit),
        downloadBytes: down,
        uploadBytes: up,
      });
    }
  }

  const sorted = Array.from(buckets.values())
    .map((entry) => ({
      ...entry,
      totalBytes: entry.downloadBytes + entry.uploadBytes,
    }))
    .filter((entry) => entry.totalBytes > 0)
    .sort((a, b) => {
      if (b.totalBytes !== a.totalBytes) return b.totalBytes - a.totalBytes;
      return a.displayName.localeCompare(b.displayName);
    });

  const grandTotal = sorted.reduce((sum, item) => sum + item.totalBytes, 0);
  return sorted.map((item) => {
    const sharePercent = formatTrafficSharePercent(item.totalBytes, grandTotal);
    return {
      ...item,
      sharePercent,
      shareLabel: formatTrafficShareLabel(sharePercent),
    };
  });
}

function aggregateConnectionsByApp(
  connections: readonly MobileConnectionItem[],
  options: {
    includeZeroBytes: boolean;
    installedAppsByPackage?: ReadonlyMap<string, InstalledAndroidApp> | null;
  },
): TrafficAppDistributionItem[] {
  interface MutableAppBucket {
    appKey: string;
    label: string;
    iconId: AppIconId | null;
    nativeIconUrl: string | null;
    hasProcessName: boolean;
    hosts: Set<string>;
    count: number;
    downloadBytes: number;
    uploadBytes: number;
    latestStartedAtUnixMs: number | null;
  }

  const map = new Map<string, MutableAppBucket>();
  for (const conn of connections) {
    const identity = resolveConnectionAppIdentity(conn, options.installedAppsByPackage);
    const down = safeNonNegativeBytes(conn.downloadBytes);
    const up = safeNonNegativeBytes(conn.uploadBytes);
    const startedAt = validTimestampMs(conn.startedAtUnixMs);
    const cleanHost = conn.host.trim();

    let entry = map.get(identity.groupKey);
    if (!entry) {
      entry = {
        appKey: identity.groupKey,
        label: identity.stageLabel,
        iconId: identity.stageIconId ?? identity.cardIconId ?? null,
        nativeIconUrl: identity.nativeIconUrl ?? null,
        hasProcessName: Boolean(identity.processLabel),
        hosts: new Set(),
        count: 0,
        downloadBytes: 0,
        uploadBytes: 0,
        latestStartedAtUnixMs: null,
      };
      map.set(identity.groupKey, entry);
    }

    entry.count += 1;
    entry.downloadBytes += down;
    entry.uploadBytes += up;
    if (!entry.iconId && (identity.stageIconId || identity.cardIconId)) {
      entry.iconId = identity.stageIconId ?? identity.cardIconId;
    }
    if (!entry.nativeIconUrl && identity.nativeIconUrl) {
      entry.nativeIconUrl = identity.nativeIconUrl;
    }
    if (cleanHost) entry.hosts.add(cleanHost);
    if (
      startedAt !== null &&
      (entry.latestStartedAtUnixMs === null || startedAt > entry.latestStartedAtUnixMs)
    ) {
      entry.latestStartedAtUnixMs = startedAt;
    }
  }

  for (const entry of map.values()) {
    if (!entry.hasProcessName && entry.hosts.size === 1) {
      const onlyHost = Array.from(entry.hosts)[0];
      if (onlyHost) entry.label = onlyHost.replace(/^www\./i, '');
    }
  }

  const sorted = Array.from(map.values())
    .map((entry) => ({
      appKey: entry.appKey,
      label: entry.label,
      iconId: entry.iconId,
      nativeIconUrl: entry.nativeIconUrl,
      count: entry.count,
      downloadBytes: entry.downloadBytes,
      uploadBytes: entry.uploadBytes,
      totalBytes: entry.downloadBytes + entry.uploadBytes,
      latestStartedAtUnixMs: entry.latestStartedAtUnixMs,
    }))
    .filter((entry) => (options.includeZeroBytes ? true : entry.totalBytes > 0))
    .sort((a, b) => {
      if (b.totalBytes !== a.totalBytes) return b.totalBytes - a.totalBytes;
      if (b.count !== a.count) return b.count - a.count;
      return a.label.localeCompare(b.label);
    });

  const grandTotal = sorted.reduce((sum, item) => sum + item.totalBytes, 0);
  return sorted.map((item) => {
    const sharePercent = formatTrafficSharePercent(item.totalBytes, grandTotal);
    return {
      ...item,
      sharePercent,
      shareLabel: formatTrafficShareLabel(sharePercent),
    };
  });
}

/**
 * Active-connection traffic distribution grouped by app/host.
 * Only shown under the default live/today view and explicitly labeled "当前连接"
 * in detail views; never shown as monthly, 3-month, or custom historical totals.
 */
export function buildAppTrafficDistribution(
  connections: readonly MobileConnectionItem[],
  period: TrafficStatsPeriod,
  installedAppsByPackage?: ReadonlyMap<string, InstalledAndroidApp> | null,
): TrafficAppDistributionItem[] {
  if (period !== 'today') return [];
  return aggregateConnectionsByApp(connections, {
    includeZeroBytes: false,
    installedAppsByPackage,
  });
}

/**
 * Active-connection traffic distribution grouped by outbound rule group
 * (e.g. 流媒体, 自动选择, 直连). Never impersonates historical periods.
 */
export function buildRuleTrafficDistribution(
  connections: readonly MobileConnectionItem[],
  period: TrafficStatsPeriod,
): TrafficRuleDistributionItem[] {
  if (period !== 'today') return [];

  interface MutableRuleBucket {
    ruleKey: string;
    label: string;
    count: number;
    downloadBytes: number;
    uploadBytes: number;
    latestStartedAtUnixMs: number | null;
  }

  const map = new Map<string, MutableRuleBucket>();
  for (const conn of connections) {
    const { ruleKey, label } = resolveTrafficRuleIdentity(conn);
    const down = safeNonNegativeBytes(conn.downloadBytes);
    const up = safeNonNegativeBytes(conn.uploadBytes);
    const startedAt = validTimestampMs(conn.startedAtUnixMs);

    let entry = map.get(ruleKey);
    if (!entry) {
      entry = {
        ruleKey,
        label,
        count: 0,
        downloadBytes: 0,
        uploadBytes: 0,
        latestStartedAtUnixMs: null,
      };
      map.set(ruleKey, entry);
    }

    entry.count += 1;
    entry.downloadBytes += down;
    entry.uploadBytes += up;
    if (
      startedAt !== null &&
      (entry.latestStartedAtUnixMs === null || startedAt > entry.latestStartedAtUnixMs)
    ) {
      entry.latestStartedAtUnixMs = startedAt;
    }
  }

  const sorted = Array.from(map.values())
    .map((entry) => ({
      ...entry,
      totalBytes: entry.downloadBytes + entry.uploadBytes,
    }))
    .filter((entry) => entry.totalBytes > 0)
    .sort((a, b) => {
      if (b.totalBytes !== a.totalBytes) return b.totalBytes - a.totalBytes;
      if (b.count !== a.count) return b.count - a.count;
      return a.label.localeCompare(b.label);
    });

  const grandTotal = sorted.reduce((sum, item) => sum + item.totalBytes, 0);
  return sorted.map((item) => {
    const sharePercent = formatTrafficSharePercent(item.totalBytes, grandTotal);
    return {
      ...item,
      sharePercent,
      shareLabel: formatTrafficShareLabel(sharePercent),
    };
  });
}

function aggregateConnectionsByNode(
  connections: readonly MobileConnectionItem[],
  nodeIconStyle: NodeIconStyle,
  staticExit?: StaticExitStageContext | null,
): TrafficNodeBreakdownItem[] {
  interface MutableNodeBreakdown {
    nodeKey: string;
    rawTag: string;
    displayName: string;
    isDirect: boolean;
    count: number;
    downloadBytes: number;
    uploadBytes: number;
    latestStartedAtUnixMs: number | null;
  }

  const map = new Map<string, MutableNodeBreakdown>();

  for (const conn of connections) {
    const hops = resolveConnectionHops(conn).hops;
    const down = safeNonNegativeBytes(conn.downloadBytes);
    const up = safeNonNegativeBytes(conn.uploadBytes);
    const startedAt = validTimestampMs(conn.startedAtUnixMs);

    const seenKeys = new Set<string>();
    for (const hop of hops) {
      const nodeKey = normalizeTrafficNodeKey(hop);
      if (seenKeys.has(nodeKey)) continue;
      seenKeys.add(nodeKey);

      const direct = nodeKey === 'direct' || isDirectTag(hop);
      const rawTag = direct ? '直连' : hop;
      const displayName = direct
        ? '直连'
        : formatConnectionNodeLabel(hop, nodeIconStyle, staticExit);

      let entry = map.get(nodeKey);
      if (!entry) {
        entry = {
          nodeKey,
          rawTag,
          displayName,
          isDirect: direct,
          count: 0,
          downloadBytes: 0,
          uploadBytes: 0,
          latestStartedAtUnixMs: null,
        };
        map.set(nodeKey, entry);
      }

      entry.count += 1;
      entry.downloadBytes += down;
      entry.uploadBytes += up;
      if (
        startedAt !== null &&
        (entry.latestStartedAtUnixMs === null || startedAt > entry.latestStartedAtUnixMs)
      ) {
        entry.latestStartedAtUnixMs = startedAt;
      }
    }
  }

  const sorted = Array.from(map.values())
    .map((entry) => ({
      ...entry,
      totalBytes: entry.downloadBytes + entry.uploadBytes,
    }))
    .sort((a, b) => {
      if (b.totalBytes !== a.totalBytes) return b.totalBytes - a.totalBytes;
      if (b.count !== a.count) return b.count - a.count;
      return a.displayName.localeCompare(b.displayName);
    });

  const grandTotal = sorted.reduce((sum, item) => sum + item.totalBytes, 0);
  return sorted.map((item) => {
    const sharePercent = formatTrafficSharePercent(item.totalBytes, grandTotal);
    return {
      ...item,
      sharePercent,
      shareLabel: formatTrafficShareLabel(sharePercent),
    };
  });
}

/**
 * Node detail breakdown: group active connections that pass through `targetNodeKey`
 * (as relay OR exit) by app.
 */
export function buildNodeAppBreakdown(
  connections: readonly MobileConnectionItem[],
  targetNodeKey: string,
  installedAppsByPackage?: ReadonlyMap<string, InstalledAndroidApp> | null,
): TrafficAppDistributionItem[] {
  const matching = connections.filter((conn) =>
    connectionPassesThroughNode(conn, targetNodeKey),
  );
  return aggregateConnectionsByApp(matching, {
    includeZeroBytes: true,
    installedAppsByPackage,
  });
}

/**
 * App detail breakdown: group active connections belonging strictly to `targetAppKey`
 * by node (including relay hops).
 */
export function buildAppNodeBreakdown(
  connections: readonly MobileConnectionItem[],
  targetAppKey: string,
  nodeIconStyle: NodeIconStyle = 'letter',
  staticExit?: StaticExitStageContext | null,
  installedAppsByPackage?: ReadonlyMap<string, InstalledAndroidApp> | null,
): TrafficNodeBreakdownItem[] {
  const target = targetAppKey.trim();
  if (!target) return [];
  const matching = connections.filter(
    (conn) => resolveConnectionAppIdentity(conn, installedAppsByPackage).groupKey === target,
  );
  return aggregateConnectionsByNode(matching, nodeIconStyle, staticExit);
}

/**
 * Rule detail breakdown: group active connections belonging strictly to `targetRuleKey`
 * by node (including relay hops).
 */
export function buildRuleNodeBreakdown(
  connections: readonly MobileConnectionItem[],
  targetRuleKey: string,
  nodeIconStyle: NodeIconStyle = 'letter',
  staticExit?: StaticExitStageContext | null,
): TrafficNodeBreakdownItem[] {
  const target = targetRuleKey.trim();
  if (!target) return [];
  const matching = connections.filter(
    (conn) => resolveTrafficRuleIdentity(conn).ruleKey === target,
  );
  return aggregateConnectionsByNode(matching, nodeIconStyle, staticExit);
}

/**
 * Filter active connections for the drill-down request list from Node / App / Rule detail.
 */
export function filterTrafficRequests(
  connections: readonly MobileConnectionItem[],
  filter: TrafficRequestsFilter,
  installedAppsByPackage?: ReadonlyMap<string, InstalledAndroidApp> | null,
): MobileConnectionItem[] {
  const normalizedNode = normalizeTrafficNodeKey(filter.nodeKey);
  const matching = connections.filter((conn) => {
    if (!connectionPassesThroughNode(conn, normalizedNode)) return false;
    if (filter.mode === 'rule-node') {
      return resolveTrafficRuleIdentity(conn).ruleKey === filter.ruleKey.trim();
    }
    return resolveConnectionAppIdentity(conn, installedAppsByPackage).groupKey === filter.appKey.trim();
  });

  return matching.sort((a, b) => {
    const aTotal = safeNonNegativeBytes(a.downloadBytes) + safeNonNegativeBytes(a.uploadBytes);
    const bTotal = safeNonNegativeBytes(b.downloadBytes) + safeNonNegativeBytes(b.uploadBytes);
    if (bTotal !== aTotal) return bTotal - aTotal;
    const aStart = validTimestampMs(a.startedAtUnixMs) ?? 0;
    const bStart = validTimestampMs(b.startedAtUnixMs) ?? 0;
    if (bStart !== aStart) return bStart - aStart;
    return a.flowId.localeCompare(b.flowId);
  });
}
