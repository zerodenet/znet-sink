import type { MobileConnectionItem } from './demo-data';
import {
  getStageAnimationLegDurationMs,
  getStageAnimationSpeedMultiplier,
  integrateStageSpeedMotion,
  REDUCED_MOTION_LEG_DURATION_MS,
  solveStageSpeedCrossingDtMs,
  STAGE_BASE_SEGMENT_DURATION_MS,
  type CubicSegment,
  type StageAnimationPhase,
} from '$lib/features/mobile-v2/dog-kinematics';
import { cleanNodeDisplayName, extractNodeRegion } from '$lib/features/mobile-v2/helpers';
import type { GuiConnectionItem } from '$lib/types/gui-api';
import type { NodeIconStyle } from './state.svelte';
import type { StaticExitMode } from './static-exit-draft.svelte';

export type AppIconId =
  | 'youtube'
  | 'instagram'
  | 'chrome'
  | 'telegram'
  | 'github'
  | 'discord'
  | 'netflix'
  | 'spotify'
  | 'whatsapp';

export type ConnectionFilterMode = 'app' | 'rule' | 'request';
export type ConnectionSortMode = 'latest' | 'count' | 'traffic';
export type ConnectionTrafficDirection = 'desc' | 'asc';

export interface ConnectionThroughputSample {
  bytesDown: number;
  bytesUp: number;
  sampledAtMs: number;
  startedAtUnixMs?: number;
}

export interface ConnectionRuleIdentity {
  ruleKey: string;
  label: string;
}

export interface StaticExitStageContext {
  enabled: boolean;
  mode: StaticExitMode;
  proxyNames?: readonly string[];
}

export interface ConnectionAppIdentity {
  /** Grouping key for left stage column and "按应用" mode. */
  groupKey: string;
  /** Label shown in stage left card (process name if provided, otherwise real address). */
  stageLabel: string;
  /** Real process name if present in connection data; null when absent (never fabricated). */
  processLabel: string | null;
  /** Recognized theSVG icon for the left stage app card (null when unrecognized). */
  stageIconId: AppIconId | null;
  /** Recognized theSVG icon for the bottom connection card (null when unrecognized). */
  cardIconId: AppIconId | null;
}

export interface ConnectionHopInfo {
  isDirect: boolean;
  isChained: boolean;
  relayNode: string | null;
  exitNode: string;
  /** Ordered outbound hop names (1 item for normal/direct, >=2 for chained proxy). */
  hops: string[];
}

export interface StageColumnCard {
  id: string;
  column: 'app' | 'rule' | 'relay' | 'node';
  label: string;
  secondaryLabel?: string;
  /** Optional formatted count line (e.g. "国内 14 个连接" in static direct-cn mode). */
  countLabel?: string;
  count: number;
  iconId?: AppIconId | null;
  rawNodeName?: string;
  isDirect?: boolean;
  isStaticExit?: boolean;
  /** Compact horizontal direct card placed at bottom-right in 4-column chained layout. */
  isChainedDirectCard?: boolean;
  sharePercent?: number;
  x: number;
  y: number;
  width: number;
  height: number;
  centerY: number;
  active: boolean;
}

export interface StageWire {
  id: string;
  d: string;
  segment: CubicSegment;
  kind: 'inactive-rose' | 'inactive-muted' | 'inactive-strong' | 'active-app' | 'active-relay' | 'active-node';
  active: boolean;
  orderIndex?: number;
}

export interface StageFlowRoute {
  flowId: string;
  isDirect: boolean;
  isChained: boolean;
  /** Ordered station card IDs: [appId, ruleId, nodeId] or [appId, ruleId, relayId, nodeId]. */
  stationIds: string[];
  /** Ordered canonical edge keys ("fromId->toId") matching drawn stage wires. */
  edgeKeys: string[];
  /** Ordered wires along this flow's exact route. */
  wires: StageWire[];
  /** Ordered cubic segments along this flow's exact route. */
  segments: CubicSegment[];
}

export interface StageAnimationRun {
  runId: number;
  flowId: string;
  phase: StageAnimationPhase;
  /** Number of outbound->return round trips started for this flow (starts at 1). */
  tripCount: number;
  /** Timestamp (ms) when the current phase began. */
  phaseStartedAtMs: number;
  /** Timestamp (ms) when this run was originally spawned. */
  startedAtMs: number;
  /** Whether this run runs under prefers-reduced-motion (fixed calm timing, independent of speed). */
  reducedMotion: boolean;
  /** Checkpoint timestamp (ms) at which phaseProgress and speedMultiplier were committed. */
  stateAtMs: number;
  /** Committed normalized progress in [0, 1] along the current moving leg at stateAtMs. */
  phaseProgress: number;
  /** Instantaneous speed multiplier (relative to 1200ms/segment baseline) at stateAtMs. */
  speedMultiplier: number;
  /** Target speed multiplier derived from this flow's current directional rate. */
  targetSpeedMultiplier: number;
  /** Effective single-connection directional rate (B/s) driving targetSpeedMultiplier, or null if unknown. */
  effectiveRateBps: number | null;
  /** Projected duration (ms) for the outbound leg along this flow's route at its current rate. */
  outboundDurationMs: number;
  /** Projected duration (ms) for the return leg along this flow's route at its current rate. */
  returnDurationMs: number;
  /** Baseline downloadBytes for detecting return data on the current trip (0 on trip 1; latest observed on subsequent trips). */
  baselineDownloadBytes: number;
  /** Latest observed downloadBytes for this flow. */
  lastObservedDownloadBytes: number;
  /** Latest observed uploadBytes for this flow. */
  lastObservedUploadBytes: number;
  /** Baseline downloadBytes recorded when the current return leg began. */
  returnBaselineDownloadBytes: number;
  /** Baseline uploadBytes recorded when the current return leg began. */
  returnBaselineUploadBytes: number;
  /** Latest observed positive throughputDownBps (0 when idle or absent). */
  lastThroughputDownBps: number;
  /** Latest observed positive throughputUpBps (0 when idle or absent). */
  lastThroughputUpBps: number;
  /** Timestamp (ms) of last download byte sample for fallback rate estimation. */
  lastDownSampleAtMs: number;
  /** Timestamp (ms) of last upload byte sample for fallback rate estimation. */
  lastUpSampleAtMs: number;
  /** Download bytes at lastDownSampleAtMs. */
  lastSampledDownloadBytes: number;
  /** Upload bytes at lastUpSampleAtMs. */
  lastSampledUploadBytes: number;
  /** Estimated download rate (B/s) from byte deltas when throughputDownBps is absent. */
  estimatedDownBps: number | null;
  /** Estimated upload rate (B/s) from byte deltas when throughputUpBps is absent. */
  estimatedUpBps: number | null;
  /** Latest resolved download rate (B/s): explicit throughputDownBps or byte-delta estimate. */
  resolvedDownBps: number | null;
  /** Latest resolved upload rate (B/s): explicit throughputUpBps or byte-delta estimate. */
  resolvedUpBps: number | null;
  /** Latched true once this connection observes downloadBytes increase or throughputDownBps > 0 for the current trip. */
  returnReady: boolean;
  /** True when the live connection is still transferring data so return completion starts another outbound trip. */
  continueTransferring: boolean;
  /** True if the flow disappeared from active connections before finishing. */
  flowClosed: boolean;
  isDirect: boolean;
  isChained: boolean;
  stationIds: string[];
  edgeKeys: string[];
  segments: CubicSegment[];
  wires: StageWire[];
}

export interface StageRunMotionState {
  progress: number;
  speedMultiplier: number;
  segmentDurationMs: number;
  effectiveRateBps: number | null;
}

export interface StageAnimationQueueState {
  initialized: boolean;
  nextRunId: number;
  seenFlowIds: Set<string>;
  runs: StageAnimationRun[];
}

export const MAX_CONCURRENT_STAGE_ANIMATIONS = 8;
export const SAME_ROUTE_BATCH_STAGGER_MS = 160;
const MAX_SEEN_FLOW_IDS = 4096;

export interface ConnectionsStageModel {
  width: number;
  height: number;
  isChainedLayout: boolean;
  hasStaticExit: boolean;
  columnCaptions: Array<{ label: string; left: number; width: number }>;
  apps: StageColumnCard[];
  rules: StageColumnCard[];
  relays: StageColumnCard[];
  nodes: StageColumnCard[];
  inactiveWires: StageWire[];
  activeWires: StageWire[];
  activeSegments: CubicSegment[];
  activeStationIds: string[];
  activeFlowId: string | null;
  /** Per-request routes keyed by real flowId for every connection staged on screen. */
  flowRoutes: Record<string, StageFlowRoute>;
}

export interface StageFocusTarget {
  column: 'app' | 'rule' | 'relay' | 'node';
  id: string;
}

export interface ConnectionAppSummary {
  groupKey: string;
  label: string;
  iconId: AppIconId | null;
  count: number;
  downBps: number | null;
  upBps: number | null;
  totalBytes: number;
  latestStartedAtUnixMs: number | null;
  items: MobileConnectionItem[];
}

export interface ConnectionRuleSummary {
  ruleKey: string;
  label: string;
  count: number;
  downBps: number | null;
  upBps: number | null;
  totalBytes: number;
  latestStartedAtUnixMs: number | null;
  items: MobileConnectionItem[];
}

const PROCESS_APP_MATCHERS: ReadonlyArray<{
  iconId: AppIconId;
  displayName: string;
  pattern: RegExp;
}> = [
  { iconId: 'youtube', displayName: 'YouTube', pattern: /(?:^|[._\-\s/])(youtube|com\.google\.android\.youtube)(?:$|[._\-\s/])/i },
  { iconId: 'instagram', displayName: 'Instagram', pattern: /(?:^|[._\-\s/])(instagram|com\.instagram\.android)(?:$|[._\-\s/])/i },
  { iconId: 'chrome', displayName: 'Chrome', pattern: /(?:^|[._\-\s/])(chrome|chromium|com\.android\.chrome)(?:$|[._\-\s/])/i },
  { iconId: 'telegram', displayName: 'Telegram', pattern: /(?:^|[._\-\s/])(telegram|org\.telegram\.messenger|org\.telegram\.plus|nekogram)(?:$|[._\-\s/])/i },
  { iconId: 'github', displayName: 'GitHub', pattern: /(?:^|[._\-\s/])(github|com\.github\.android)(?:$|[._\-\s/])/i },
  { iconId: 'discord', displayName: 'Discord', pattern: /(?:^|[._\-\s/])(discord|com\.discord)(?:$|[._\-\s/])/i },
  { iconId: 'netflix', displayName: 'Netflix', pattern: /(?:^|[._\-\s/])(netflix|com\.netflix\.mediaclient)(?:$|[._\-\s/])/i },
  { iconId: 'spotify', displayName: 'Spotify', pattern: /(?:^|[._\-\s/])(spotify|com\.spotify\.music)(?:$|[._\-\s/])/i },
  { iconId: 'whatsapp', displayName: 'WhatsApp', pattern: /(?:^|[._\-\s/])(whatsapp|com\.whatsapp)(?:$|[._\-\s/])/i },
];

const HOST_ICON_MATCHERS: ReadonlyArray<{ iconId: AppIconId; pattern: RegExp }> = [
  { iconId: 'youtube', pattern: /(?:^|\.)(youtube\.com|youtu\.be|googlevideo\.com|ytimg\.com|youtube-nocookie\.com)$/i },
  { iconId: 'instagram', pattern: /(?:^|\.)(instagram\.com|cdninstagram\.com|ig\.me)$/i },
  { iconId: 'telegram', pattern: /(?:^|\.)(telegram\.org|telegram\.me|t\.me|telegra\.ph|tdesktop\.com|telesco\.pe)$/i },
  { iconId: 'github', pattern: /(?:^|\.)(github\.com|githubusercontent\.com|github\.io|githubassets\.com|github\.dev)$/i },
  { iconId: 'discord', pattern: /(?:^|\.)(discord\.com|discordapp\.com|discord\.gg|discordapp\.net|discord\.media)$/i },
  { iconId: 'netflix', pattern: /(?:^|\.)(netflix\.com|nflxvideo\.net|nflxso\.net|nflximg\.net|nflxext\.com)$/i },
  { iconId: 'spotify', pattern: /(?:^|\.)(spotify\.com|scdn\.co|spotifycdn\.com|spoti\.fi)$/i },
  { iconId: 'whatsapp', pattern: /(?:^|\.)(whatsapp\.com|whatsapp\.net|wa\.me)$/i },
];

const MULTI_PART_TLDS = new Set([
  'co.uk',
  'org.uk',
  'com.cn',
  'net.cn',
  'org.cn',
  'gov.cn',
  'com.hk',
  'co.jp',
  'ne.jp',
  'com.tw',
  'com.sg',
  'com.au',
  'co.kr',
]);

const STATIC_EXIT_TAG_PATTERN = /静态出口|静态代理|\bstatic[-_\s]?(?:exit|proxy)\b/i;

function stripFlagEmojis(text: string): string {
  return text
    .replace(/\p{Regional_Indicator}{2}/gu, '')
    .replace(/\s{2,}/g, ' ')
    .trim();
}

function isIpLiteral(host: string): boolean {
  const cleaned = host.replace(/^\[|\]$/g, '');
  if (/^\d{1,3}(?:\.\d{1,3}){3}$/.test(cleaned)) return true;
  if (cleaned.includes(':') && /^[0-9a-fA-F:]+$/.test(cleaned)) return true;
  return false;
}

export function normalizeHostForGroup(rawHost: string): string {
  const trimmed = (rawHost || '').trim().replace(/\.$/, '').toLowerCase();
  if (!trimmed) return '未知地址';
  if (isIpLiteral(trimmed)) return trimmed;
  const noWww = trimmed.replace(/^www\./, '');
  const parts = noWww.split('.').filter(Boolean);
  if (parts.length <= 2) return noWww;
  const lastTwo = parts.slice(-2).join('.');
  if (MULTI_PART_TLDS.has(lastTwo) && parts.length >= 3) {
    return parts.slice(-3).join('.');
  }
  return lastTwo;
}

export function matchIconFromProcess(processName?: string | null): { iconId: AppIconId; displayName: string } | null {
  const raw = (processName ?? '').trim();
  if (!raw) return null;
  for (const matcher of PROCESS_APP_MATCHERS) {
    if (matcher.pattern.test(raw)) {
      return { iconId: matcher.iconId, displayName: matcher.displayName };
    }
  }
  return null;
}

export function matchIconFromHost(host?: string | null): AppIconId | null {
  const cleaned = (host ?? '').trim().replace(/\.$/, '').toLowerCase();
  if (!cleaned || isIpLiteral(cleaned)) return null;
  for (const matcher of HOST_ICON_MATCHERS) {
    if (matcher.pattern.test(cleaned)) {
      return matcher.iconId;
    }
  }
  return null;
}

/**
 * Resolve real app/host identity for a connection without ever fabricating an app name
 * when the connection does not carry a processName.
 */
export function resolveConnectionAppIdentity(
  conn: Pick<MobileConnectionItem, 'host' | 'processName' | 'processPath'>,
): ConnectionAppIdentity {
  const rawProcess = (conn.processName ?? '').trim();
  const procMatch = matchIconFromProcess(rawProcess);
  const hostIconId = matchIconFromHost(conn.host);
  const groupedHost = normalizeHostForGroup(conn.host);

  if (rawProcess) {
    const processLabel = procMatch ? procMatch.displayName : rawProcess;
    return {
      groupKey: `proc:${processLabel.toLowerCase()}`,
      stageLabel: processLabel,
      processLabel,
      stageIconId: procMatch?.iconId ?? hostIconId,
      cardIconId: hostIconId ?? procMatch?.iconId ?? null,
    };
  }

  return {
    groupKey: `host:${groupedHost}`,
    stageLabel: groupedHost,
    processLabel: null,
    stageIconId: hostIconId,
    cardIconId: hostIconId,
  };
}

export function formatConnectionRuleLabel(
  conn: Pick<MobileConnectionItem, 'matchedRule' | 'outboundGroup' | 'isDirect'>,
): string {
  const raw = (conn.matchedRule ?? '').trim();
  const lower = raw.toLowerCase();
  if (!raw) {
    return formatOutboundGroupLabel(conn.outboundGroup, conn.isDirect);
  }
  if (lower === 'direct' || raw === '直连' || raw === '直连模式') return '直连';
  if (lower === 'reject' || lower === 'block' || raw === '拒绝') return '拒绝';
  if (lower === 'route') return '默认路由';
  if (lower === 'final') return '默认规则';
  if (lower === 'global' || raw === '全局代理') return '全局代理';
  if (lower === 'dns') return 'DNS';
  if (lower === 'pending') return '待定';
  return raw;
}

export function formatStageRuleLabel(
  conn: Pick<MobileConnectionItem, 'matchedRule' | 'outboundGroup' | 'isDirect'>,
): string {
  const full = formatConnectionRuleLabel(conn);
  const compact = full
    .replace(
      /^(?:DOMAIN-SUFFIX|DOMAIN-KEYWORD|DOMAIN|IP-CIDR6?|RULE-SET|GEOIP|GEOSITE|PROCESS-NAME|SUFFIX|KEYWORD|后缀|域名|关键词|规则集)\s*[,:：\s]\s*/i,
      '',
    )
    .trim();
  return compact || full;
}

export function formatOutboundGroupLabel(raw: string, isDirect = false): string {
  const trimmed = (raw || '').trim();
  const lower = trimmed.toLowerCase();
  if (!trimmed) return isDirect ? '直连' : '自动选择';
  if (lower === 'direct' || trimmed === '直连') return '直连';
  if (lower === 'reject' || lower === 'block' || trimmed === '拒绝') return '拒绝';
  return trimmed;
}

export function isDirectTag(raw: string): boolean {
  const trimmed = (raw || '').trim();
  const lower = trimmed.toLowerCase();
  return !trimmed || lower === 'direct' || trimmed === '直连';
}

export function isStaticExitTag(
  raw: string | undefined | null,
  staticExit?: StaticExitStageContext | null,
): boolean {
  const trimmed = (raw ?? '').trim();
  if (!trimmed || isDirectTag(trimmed)) return false;
  if (STATIC_EXIT_TAG_PATTERN.test(trimmed)) return true;
  if (staticExit?.enabled && Array.isArray(staticExit.proxyNames) && staticExit.proxyNames.length > 0) {
    const lowerRaw = trimmed.toLowerCase();
    const lowerClean = stripFlagEmojis(cleanNodeDisplayName(trimmed)).toLowerCase();
    for (const proxyName of staticExit.proxyNames) {
      const candidate = proxyName.trim().toLowerCase();
      if (!candidate) continue;
      if (candidate === lowerRaw || (lowerClean && candidate === lowerClean)) {
        return true;
      }
    }
  }
  return false;
}

export function formatConnectionNodeLabel(
  raw: string,
  nodeIconStyle: NodeIconStyle,
  staticExit?: StaticExitStageContext | null,
): string {
  const trimmed = (raw || '').trim();
  const lower = trimmed.toLowerCase();
  if (!trimmed || lower === 'direct' || trimmed === '直连') return '直连';
  if (lower === 'reject' || lower === 'block' || trimmed === '拒绝') return '拒绝';
  if (isStaticExitTag(trimmed, staticExit)) return '静态出口';
  const stripped = stripFlagEmojis(cleanNodeDisplayName(trimmed));
  if (stripped) return stripped;
  if (nodeIconStyle === 'flag') return trimmed;
  return extractNodeRegion(trimmed).code || trimmed;
}

export function resolveConnectionHops(
  conn: Pick<MobileConnectionItem, 'outboundNode' | 'isDirect' | 'relayChain'>,
): ConnectionHopInfo {
  const rawOutbound = (conn.outboundNode || '').trim();
  const directOutbound = conn.isDirect || isDirectTag(rawOutbound);

  const normalizedChain: string[] = [];
  for (const hop of conn.relayChain ?? []) {
    const trimmed = hop.trim();
    if (!trimmed) continue;
    if (normalizedChain[normalizedChain.length - 1] !== trimmed) {
      normalizedChain.push(trimmed);
    }
  }

  if (directOutbound && normalizedChain.length === 0) {
    return {
      isDirect: true,
      isChained: false,
      relayNode: null,
      exitNode: '直连',
      hops: ['直连'],
    };
  }

  const exitCandidate = directOutbound ? '直连' : rawOutbound || '直连';
  if (normalizedChain.length >= 2) {
    const hops = normalizedChain;
    return {
      isDirect: false,
      isChained: true,
      relayNode: hops[0],
      exitNode: hops[hops.length - 1],
      hops,
    };
  }

  if (normalizedChain.length === 1 && !directOutbound && normalizedChain[0] !== exitCandidate) {
    const hops = [normalizedChain[0], exitCandidate];
    return {
      isDirect: false,
      isChained: true,
      relayNode: hops[0],
      exitNode: hops[1],
      hops,
    };
  }

  return {
    isDirect: directOutbound,
    isChained: false,
    relayNode: null,
    exitNode: exitCandidate,
    hops: [exitCandidate],
  };
}

export function formatConnectionActivityTime(startedAtUnixMs?: number | null): string | null {
  if (typeof startedAtUnixMs !== 'number' || !Number.isFinite(startedAtUnixMs) || startedAtUnixMs <= 0) {
    return null;
  }
  const date = new Date(startedAtUnixMs);
  if (Number.isNaN(date.getTime())) {
    return null;
  }
  const hh = String(date.getHours()).padStart(2, '0');
  const mm = String(date.getMinutes()).padStart(2, '0');
  const ss = String(date.getSeconds()).padStart(2, '0');
  return `${hh}:${mm}:${ss}`;
}

export function resolveConnectionRuleIdentity(
  conn: Pick<MobileConnectionItem, 'matchedRule' | 'outboundGroup' | 'isDirect'>,
): ConnectionRuleIdentity {
  const label = formatConnectionRuleLabel(conn);
  return {
    ruleKey: `rule:${label}`,
    label,
  };
}

function validTimestampMs(value: number | undefined | null): number | null {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : null;
}

function validRateBps(value: number | undefined | null): number | null {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null;
}

/**
 * Derive recent per-connection throughput (bytes/sec) from explicit backend fields
 * or, when absent, from byte deltas divided by actual elapsed sample interval (~1s).
 * Never fabricates rates from cumulative lifetime bytes on a first sample.
 */
export function deriveSampledConnectionRates(
  items: readonly Pick<
    GuiConnectionItem,
    'flowId' | 'bytesDown' | 'bytesUp' | 'throughputDownBps' | 'throughputUpBps' | 'startedAtUnixMs'
  >[],
  prevSamples: ReadonlyMap<string, ConnectionThroughputSample>,
  nowMs: number,
): {
  rates: Map<string, { downBps?: number; upBps?: number }>;
  nextSamples: Map<string, ConnectionThroughputSample>;
} {
  const rates = new Map<string, { downBps?: number; upBps?: number }>();
  const nextSamples = new Map<string, ConnectionThroughputSample>();

  for (const item of items) {
    const bytesDown =
      typeof item.bytesDown === 'number' && Number.isFinite(item.bytesDown) && item.bytesDown >= 0
        ? item.bytesDown
        : 0;
    const bytesUp =
      typeof item.bytesUp === 'number' && Number.isFinite(item.bytesUp) && item.bytesUp >= 0
        ? item.bytesUp
        : 0;
    const startedAtUnixMs = validTimestampMs(item.startedAtUnixMs) ?? undefined;
    const explicitDown = validRateBps(item.throughputDownBps) ?? undefined;
    const explicitUp = validRateBps(item.throughputUpBps) ?? undefined;

    const prev = prevSamples.get(item.flowId);
    const sameLifetime =
      prev !== undefined &&
      (prev.startedAtUnixMs === undefined ||
        startedAtUnixMs === undefined ||
        prev.startedAtUnixMs === startedAtUnixMs);
    const dtMs = prev ? nowMs - prev.sampledAtMs : 0;

    let downBps = explicitDown;
    let upBps = explicitUp;

    if (sameLifetime && dtMs > 0) {
      if (downBps === undefined && bytesDown >= prev.bytesDown) {
        downBps = Math.round(((bytesDown - prev.bytesDown) * 1000) / dtMs);
      }
      if (upBps === undefined && bytesUp >= prev.bytesUp) {
        upBps = Math.round(((bytesUp - prev.bytesUp) * 1000) / dtMs);
      }
    }

    rates.set(item.flowId, { downBps, upBps });
    nextSamples.set(item.flowId, {
      bytesDown,
      bytesUp,
      sampledAtMs: nowMs,
      startedAtUnixMs,
    });
  }

  return { rates, nextSamples };
}

export function formatConnectionRateBps(bps: number | undefined | null): string | null {
  if (typeof bps !== 'number' || !Number.isFinite(bps) || bps < 0) {
    return null;
  }
  if (bps >= 1_000_000_000) {
    return `${(bps / 1_000_000_000).toFixed(1)} GB/s`;
  }
  if (bps >= 1_000_000) {
    const val = bps / 1_000_000;
    return `${val >= 100 ? Math.round(val) : val.toFixed(1)} MB/s`;
  }
  if (bps >= 1_000) {
    return `${Math.round(bps / 1_000)} KB/s`;
  }
  return `${Math.round(bps)} B/s`;
}

export function summarizeConnectionRates(
  connections: readonly MobileConnectionItem[],
  fallbackDownBps: number,
  fallbackUpBps: number,
  hasFallbackSample: boolean,
): { downBps: number | null; upBps: number | null } {
  let downSum = 0;
  let upSum = 0;
  let hasPerFlowDown = false;
  let hasPerFlowUp = false;

  for (const conn of connections) {
    if (
      typeof conn.throughputDownBps === 'number' &&
      Number.isFinite(conn.throughputDownBps) &&
      conn.throughputDownBps >= 0
    ) {
      downSum += conn.throughputDownBps;
      hasPerFlowDown = true;
    }
    if (
      typeof conn.throughputUpBps === 'number' &&
      Number.isFinite(conn.throughputUpBps) &&
      conn.throughputUpBps >= 0
    ) {
      upSum += conn.throughputUpBps;
      hasPerFlowUp = true;
    }
  }

  const downBps = hasPerFlowDown
    ? downSum
    : hasFallbackSample && Number.isFinite(fallbackDownBps) && fallbackDownBps >= 0
      ? fallbackDownBps
      : null;

  const upBps = hasPerFlowUp
    ? upSum
    : hasFallbackSample && Number.isFinite(fallbackUpBps) && fallbackUpBps >= 0
      ? fallbackUpBps
      : null;

  return { downBps, upBps };
}

function connectionActivityScore(conn: MobileConnectionItem): number {
  const downRate = typeof conn.throughputDownBps === 'number' && Number.isFinite(conn.throughputDownBps) ? conn.throughputDownBps : 0;
  const upRate = typeof conn.throughputUpBps === 'number' && Number.isFinite(conn.throughputUpBps) ? conn.throughputUpBps : 0;
  const rateScore = (downRate + upRate) * 1000;
  const byteScore = (conn.downloadBytes || 0) + (conn.uploadBytes || 0);
  return rateScore + byteScore;
}

function makeCubicPath(x0: number, y0: number, x3: number, y3: number, bendRatio = 0.44): {
  d: string;
  segment: CubicSegment;
} {
  const dx = x3 - x0;
  const c1x = x0 + dx * bendRatio;
  const c2x = x3 - dx * bendRatio;
  const segment: CubicSegment = [
    { x: x0, y: y0 },
    { x: c1x, y: y0 },
    { x: c2x, y: y3 },
    { x: x3, y: y3 },
  ];
  const d = `M${x0.toFixed(1)} ${y0.toFixed(1)} C${c1x.toFixed(1)} ${y0.toFixed(1)}, ${c2x.toFixed(1)} ${y3.toFixed(1)}, ${x3.toFixed(1)} ${y3.toFixed(1)}`;
  return { d, segment };
}

function getCenters(count: number, presets: Record<number, readonly number[]>): number[] {
  const clamped = Math.max(1, Math.min(4, count));
  return [...(presets[clamped] ?? presets[4])];
}

const APP_CENTERS: Record<number, readonly number[]> = {
  1: [148],
  2: [104, 188],
  3: [78, 148, 218],
  4: [69, 121, 173, 225],
};

const RULE_CENTERS: Record<number, readonly number[]> = {
  1: [160],
  2: [112, 198],
  3: [77, 157, 237],
  4: [64, 126, 188, 250],
};

const RELAY_CENTERS_MULTI_RULE: Record<number, readonly number[]> = {
  1: [70],
  2: [70, 150],
  3: [68, 148, 228],
  4: [62, 126, 190, 254],
};

const NODE_CENTERS: Record<number, readonly number[]> = {
  1: [136],
  2: [92, 198],
  3: [72, 154, 236],
  4: [59, 129, 199, 269],
};

interface AggregatedEntry {
  id: string;
  label: string;
  count: number;
  score: number;
  iconId?: AppIconId | null;
  rawNodeName?: string;
  isDirect?: boolean;
  isStaticExit?: boolean;
  staticExitMode?: StaticExitMode;
  hasProcessName?: boolean;
  hosts?: Set<string>;
}

function pickTopWithRequired(
  map: Map<string, AggregatedEntry>,
  limit: number,
  requiredIds: readonly string[] = [],
): AggregatedEntry[] {
  const sorted = Array.from(map.values()).sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    if (b.count !== a.count) return b.count - a.count;
    return a.label.localeCompare(b.label);
  });
  const top = sorted.slice(0, limit);
  const pinnedIds = new Set<string>();
  for (const reqId of requiredIds) {
    if (!reqId || pinnedIds.has(reqId)) continue;
    const req = map.get(reqId);
    if (!req) continue;
    if (pinnedIds.size >= limit) break;
    pinnedIds.add(reqId);
    if (top.some((item) => item.id === reqId)) continue;
    if (top.length < limit) {
      top.push(req);
    } else {
      for (let i = top.length - 1; i >= 0; i -= 1) {
        if (!pinnedIds.has(top[i].id)) {
          top[i] = req;
          break;
        }
      }
    }
  }
  return top;
}

function resolveFlowStaticExitMode(
  conn: Pick<MobileConnectionItem, 'outboundGroup' | 'staticExitMode'>,
  exitNode: string,
  isDirect: boolean,
  isChained: boolean,
  staticExit?: StaticExitStageContext | null,
): { isStaticExit: boolean; mode?: StaticExitMode } {
  if (isDirect) return { isStaticExit: false };
  const explicitMode = conn.staticExitMode;
  const taggedStatic =
    Boolean(explicitMode) ||
    isStaticExitTag(exitNode, staticExit) ||
    isStaticExitTag(conn.outboundGroup, staticExit);
  if (!taggedStatic) return { isStaticExit: false };

  if (isChained) {
    return { isStaticExit: true, mode: 'chained' };
  }
  if (explicitMode === 'direct-cn' || explicitMode === 'proxy') {
    return { isStaticExit: true, mode: explicitMode };
  }
  if (staticExit?.enabled && (staticExit.mode === 'direct-cn' || staticExit.mode === 'proxy')) {
    return { isStaticExit: true, mode: staticExit.mode };
  }
  return { isStaticExit: true, mode: 'proxy' };
}

function computeNonOverlappingVerticalBoxes(
  heights: readonly number[],
  topBound = 32,
  bottomBound = 296,
): Array<{ y: number; height: number; centerY: number }> {
  const n = heights.length;
  if (n === 0) return [];
  if (n === 1) {
    const h = heights[0];
    const y = Math.round((topBound + bottomBound - h) / 2);
    return [{ y, height: h, centerY: y + h / 2 }];
  }
  const totalH = heights.reduce((acc, h) => acc + h, 0);
  const avail = Math.max(totalH, bottomBound - topBound);
  const gap = Math.max(6, (avail - totalH) / (n - 1));
  const out: Array<{ y: number; height: number; centerY: number }> = [];
  let cursorY = topBound;
  for (let i = 0; i < n; i += 1) {
    const h = heights[i];
    const y = Math.round(cursorY);
    out.push({ y, height: h, centerY: y + h / 2 });
    cursorY += h + gap;
  }
  return out;
}

export function buildConnectionsStageModel(
  connections: readonly MobileConnectionItem[],
  options: {
    stageWidth?: number;
    nodeIconStyle?: NodeIconStyle;
    focus?: StageFocusTarget | null;
    staticExit?: StaticExitStageContext | null;
    activeRunFlowIds?: readonly string[];
  } = {},
): ConnectionsStageModel {
  const nodeIconStyle = options.nodeIconStyle ?? 'letter';
  const focus = options.focus ?? null;
  const staticExit = options.staticExit ?? null;
  const height = 312;

  if (connections.length === 0) {
    return {
      width: Math.max(300, Math.round(options.stageWidth ?? 366)),
      height,
      isChainedLayout: false,
      hasStaticExit: false,
      columnCaptions: [],
      apps: [],
      rules: [],
      relays: [],
      nodes: [],
      inactiveWires: [],
      activeWires: [],
      activeSegments: [],
      activeStationIds: [],
      activeFlowId: null,
      flowRoutes: {},
    };
  }

  interface EnrichedFlow {
    conn: MobileConnectionItem;
    app: ConnectionAppIdentity;
    ruleId: string;
    ruleLabel: string;
    hops: ConnectionHopInfo;
    relayId: string | null;
    relayLabel: string | null;
    nodeId: string;
    nodeLabel: string;
    isStaticExit: boolean;
    staticExitMode?: StaticExitMode;
    score: number;
  }

  const enriched: EnrichedFlow[] = connections.map((conn) => {
    const app = resolveConnectionAppIdentity(conn);
    const ruleLabel = formatStageRuleLabel(conn);
    const ruleId = `rule:${formatConnectionRuleLabel(conn)}`;
    const hops = resolveConnectionHops(conn);
    const relayLabel = hops.relayNode
      ? formatConnectionNodeLabel(hops.relayNode, nodeIconStyle)
      : null;
    const relayId = hops.relayNode ? `relay:${hops.relayNode}` : null;
    const staticMeta = resolveFlowStaticExitMode(
      conn,
      hops.exitNode,
      hops.isDirect,
      hops.isChained,
      staticExit,
    );
    const nodeLabel = staticMeta.isStaticExit
      ? '静态出口'
      : formatConnectionNodeLabel(hops.exitNode, nodeIconStyle, staticExit);
    const nodeId = hops.isDirect ? 'node:direct' : `node:${hops.exitNode}`;
    return {
      conn,
      app,
      ruleId,
      ruleLabel,
      hops,
      relayId,
      relayLabel,
      nodeId,
      nodeLabel,
      isStaticExit: staticMeta.isStaticExit,
      staticExitMode: staticMeta.mode,
      score: connectionActivityScore(conn),
    };
  });

  const isChainedLayout = enriched.some((item) => item.hops.isChained);
  const width = Math.max(300, Math.round(options.stageWidth ?? (isChainedLayout ? 374 : 366)));

  const appMap = new Map<string, AggregatedEntry>();
  const ruleMap = new Map<string, AggregatedEntry>();
  const relayMap = new Map<string, AggregatedEntry>();
  const nodeMap = new Map<string, AggregatedEntry>();

  for (const item of enriched) {
    const appEntry = appMap.get(item.app.groupKey);
    const cleanHost = item.conn.host.trim();
    if (appEntry) {
      appEntry.count += 1;
      appEntry.score += item.score;
      if (!appEntry.iconId && item.app.stageIconId) appEntry.iconId = item.app.stageIconId;
      if (cleanHost && appEntry.hosts) appEntry.hosts.add(cleanHost);
    } else {
      appMap.set(item.app.groupKey, {
        id: item.app.groupKey,
        label: item.app.stageLabel,
        count: 1,
        score: item.score,
        iconId: item.app.stageIconId,
        hasProcessName: Boolean(item.app.processLabel),
        hosts: cleanHost ? new Set([cleanHost]) : new Set(),
      });
    }

    const ruleEntry = ruleMap.get(item.ruleId);
    if (ruleEntry) {
      ruleEntry.count += 1;
      ruleEntry.score += item.score;
    } else {
      ruleMap.set(item.ruleId, {
        id: item.ruleId,
        label: item.ruleLabel,
        count: 1,
        score: item.score,
      });
    }

    // Relay role and exit/landing role are tracked in separate maps so a node
    // acting as both a relay (for chained flows) and a direct exit (for non-chained flows)
    // is shown cleanly in both roles without merging or dropping either path.
    if (item.relayId && item.relayLabel && item.hops.relayNode) {
      const relayEntry = relayMap.get(item.relayId);
      if (relayEntry) {
        relayEntry.count += 1;
        relayEntry.score += item.score;
      } else {
        relayMap.set(item.relayId, {
          id: item.relayId,
          label: item.relayLabel,
          count: 1,
          score: item.score,
          rawNodeName: item.hops.relayNode,
          isDirect: false,
        });
      }
    }

    const nodeEntry = nodeMap.get(item.nodeId);
    if (nodeEntry) {
      nodeEntry.count += 1;
      nodeEntry.score += item.score;
      if (item.isStaticExit) {
        nodeEntry.isStaticExit = true;
        nodeEntry.label = '静态出口';
        if (item.staticExitMode === 'direct-cn' || !nodeEntry.staticExitMode) {
          nodeEntry.staticExitMode = item.staticExitMode;
        }
      }
    } else {
      nodeMap.set(item.nodeId, {
        id: item.nodeId,
        label: item.nodeLabel,
        count: 1,
        score: item.score,
        rawNodeName: item.hops.exitNode,
        isDirect: item.hops.isDirect,
        isStaticExit: item.isStaticExit,
        staticExitMode: item.staticExitMode,
      });
    }
  }

  for (const entry of appMap.values()) {
    if (!entry.hasProcessName && entry.hosts && entry.hosts.size === 1) {
      const onlyHost = Array.from(entry.hosts)[0];
      if (onlyHost) entry.label = onlyHost.replace(/^www\./i, '');
    }
  }

  // Only highlight a focused path when the user explicitly tapped a stage card;
  // never lock default stage highlight/animation onto a single high-traffic flow.
  let focusedFlow: EnrichedFlow | null = null;
  if (focus) {
    const matched = enriched.filter((item) => {
      if (focus.column === 'app') return item.app.groupKey === focus.id;
      if (focus.column === 'rule') return item.ruleId === focus.id;
      if (focus.column === 'relay') return item.relayId === focus.id;
      return item.nodeId === focus.id;
    });
    if (matched.length > 0) {
      matched.sort((a, b) => {
        if (a.hops.isDirect !== b.hops.isDirect) return a.hops.isDirect ? 1 : -1;
        if (isChainedLayout && a.hops.isChained !== b.hops.isChained) {
          return a.hops.isChained ? -1 : 1;
        }
        if (b.score !== a.score) return b.score - a.score;
        return b.conn.durationSec - a.conn.durationSec;
      });
      focusedFlow = matched[0];
    }
  }

  const enrichedByFlowId = new Map(enriched.map((item) => [item.conn.flowId, item]));
  const requiredAppIds: string[] = [];
  const requiredRuleIds: string[] = [];
  const requiredRelayIds: string[] = [];
  const requiredNodeIds: string[] = [];

  if (focusedFlow) {
    requiredAppIds.push(focusedFlow.app.groupKey);
    requiredRuleIds.push(focusedFlow.ruleId);
    if (focusedFlow.relayId) requiredRelayIds.push(focusedFlow.relayId);
    requiredNodeIds.push(focusedFlow.nodeId);
  }

  for (const flowId of options.activeRunFlowIds ?? []) {
    const item = enrichedByFlowId.get(flowId);
    if (!item) continue;
    requiredAppIds.push(item.app.groupKey);
    requiredRuleIds.push(item.ruleId);
    if (item.relayId) requiredRelayIds.push(item.relayId);
    requiredNodeIds.push(item.nodeId);
  }

  const topApps = pickTopWithRequired(appMap, 4, requiredAppIds);
  const topRules = pickTopWithRequired(ruleMap, 3, requiredRuleIds);
  const topRelays = isChainedLayout
    ? pickTopWithRequired(relayMap, 3, requiredRelayIds)
    : [];
  const topNodes = pickTopWithRequired(nodeMap, 4, requiredNodeIds);

  // Move direct node to bottom when there are other nodes (matches preview convention)
  topNodes.sort((a, b) => {
    if (Boolean(a.isDirect) !== Boolean(b.isDirect)) return a.isDirect ? 1 : -1;
    if (Boolean(a.isStaticExit) !== Boolean(b.isStaticExit)) return a.isStaticExit ? -1 : 1;
    if (b.score !== a.score) return b.score - a.score;
    return b.count - a.count;
  });

  const hasStaticExit = topNodes.some((entry) => Boolean(entry.isStaticExit));
  const hasDirectCnStatic =
    !isChainedLayout &&
    topNodes.some((entry) => entry.isStaticExit && entry.staticExitMode === 'direct-cn');

  const baseW = isChainedLayout ? 374 : 366;
  const scale = width / baseW;
  const maxNodeCount = Math.max(1, ...topNodes.map((n) => n.count));

  let appX: number;
  let appW: number;
  let ruleX: number;
  let ruleW: number;
  let relayX = 0;
  let relayW = 0;
  let nodeX: number;
  let nodeW: number;
  let columnCaptions: Array<{ label: string; left: number; width: number }>;

  if (!isChainedLayout) {
    appX = 4;
    appW = Math.round(118 * scale);
    ruleX = Math.round(156 * scale);
    ruleW = Math.round(66 * scale);
    nodeW = Math.round((hasStaticExit ? 114 : 106) * scale);
    nodeX = width - 4 - nodeW;
    columnCaptions = [
      { label: '应用', left: appX, width: appW },
      { label: '规则', left: ruleX, width: ruleW },
      { label: hasStaticExit ? '出口' : '节点', left: nodeX, width: nodeW },
    ];
  } else {
    appX = 3;
    appW = Math.round(118 * scale);
    ruleX = Math.round(139 * scale);
    ruleW = Math.round(66 * scale);
    relayX = Math.round(223 * scale);
    relayW = Math.round(54 * scale);
    nodeW = Math.round(77 * scale);
    nodeX = width - 3 - nodeW;
    columnCaptions = [
      { label: '应用', left: appX, width: appW },
      { label: '规则', left: ruleX, width: ruleW },
      { label: '中转', left: relayX, width: relayW },
      { label: '落地', left: nodeX, width: nodeW },
    ];
  }

  const appCenters = getCenters(topApps.length, APP_CENTERS);
  const ruleCenters = getCenters(topRules.length, RULE_CENTERS);
  const relayCenters =
    topRelays.length === 1 && topRules.length === 1
      ? [154]
      : getCenters(topRelays.length, RELAY_CENTERS_MULTI_RULE);

  const appCardH = 34;
  const ruleCardH = 62;
  const relayCardH = topRelays.length <= 2 ? 68 : topRelays.length === 3 ? 62 : 54;

  const apps: StageColumnCard[] = topApps.map((entry, idx) => {
    const cy = appCenters[idx];
    return {
      id: entry.id,
      column: 'app',
      label: entry.label,
      count: entry.count,
      iconId: entry.iconId ?? null,
      x: appX,
      y: Math.round(cy - appCardH / 2),
      width: appW,
      height: appCardH,
      centerY: cy,
      active: focusedFlow !== null && entry.id === focusedFlow.app.groupKey,
    };
  });

  const rules: StageColumnCard[] = topRules.map((entry, idx) => {
    const cy = ruleCenters[idx];
    return {
      id: entry.id,
      column: 'rule',
      label: entry.label,
      count: entry.count,
      x: ruleX,
      y: Math.round(cy - ruleCardH / 2),
      width: ruleW,
      height: ruleCardH,
      centerY: cy,
      active: focusedFlow !== null && entry.id === focusedFlow.ruleId,
    };
  });

  const relays: StageColumnCard[] = topRelays.map((entry, idx) => {
    const cy = relayCenters[idx];
    return {
      id: entry.id,
      column: 'relay',
      label: entry.label,
      count: entry.count,
      rawNodeName: entry.rawNodeName,
      isDirect: false,
      x: relayX,
      y: Math.round(cy - relayCardH / 2),
      width: relayW,
      height: relayCardH,
      centerY: cy,
      active: focusedFlow !== null && entry.id === focusedFlow.relayId,
    };
  });

  // Compute right-column (nodes / exits / landing) boxes cleanly without overlap
  const desiredNodeHeights = topNodes.map((entry) => {
    if (isChainedLayout) {
      if (topNodes.length <= 2) return entry.isDirect ? 76 : 84;
      return topNodes.length === 3 ? 72 : 60;
    }
    if (entry.isStaticExit) {
      return topNodes.length <= 3 ? 78 : 66;
    }
    return 54;
  });

  let nodeBoxes: Array<{ y: number; height: number; centerY: number }>;
  if (topNodes.length === 2 && topNodes[1].isDirect && isChainedLayout) {
    const h0 = desiredNodeHeights[0];
    const h1 = desiredNodeHeights[1];
    nodeBoxes = [
      { y: 36, height: h0, centerY: 36 + h0 / 2 },
      { y: 218, height: h1, centerY: 218 + h1 / 2 },
    ];
  } else if (topNodes.length === 2 && topNodes[1].isDirect && hasStaticExit) {
    const h0 = desiredNodeHeights[0];
    const h1 = desiredNodeHeights[1];
    nodeBoxes = [
      { y: 36, height: h0, centerY: 36 + h0 / 2 },
      { y: 242, height: h1, centerY: 242 + h1 / 2 },
    ];
  } else if (topNodes.length === 1 && (isChainedLayout || hasStaticExit)) {
    const h0 = desiredNodeHeights[0];
    const y0 = topRules.length > 1 ? 36 : Math.round((height - h0) / 2);
    nodeBoxes = [{ y: y0, height: h0, centerY: y0 + h0 / 2 }];
  } else if (!isChainedLayout && !hasStaticExit) {
    const centers = getCenters(topNodes.length, NODE_CENTERS);
    nodeBoxes = topNodes.map((_, idx) => {
      const h = desiredNodeHeights[idx];
      const cy = centers[idx];
      return { y: Math.round(cy - h / 2), height: h, centerY: cy };
    });
  } else {
    nodeBoxes = computeNonOverlappingVerticalBoxes(desiredNodeHeights, 32, 296);
  }

  const nodes: StageColumnCard[] = topNodes.map((entry, idx) => {
    const box = nodeBoxes[idx];
    const isChainedDirectCard = Boolean(isChainedLayout && entry.isDirect);
    const cardW = nodeW;
    const cardX = nodeX;

    let secondaryLabel: string | undefined;
    if (!isChainedLayout && entry.isStaticExit) {
      secondaryLabel = entry.staticExitMode === 'direct-cn' ? '直接落地' : '直接转发';
    }

    const countLabel =
      entry.isDirect && hasDirectCnStatic
        ? `国内 ${entry.count} 个连接`
        : `${entry.count} 个连接`;

    return {
      id: entry.id,
      column: 'node',
      label: entry.label,
      secondaryLabel,
      countLabel,
      count: entry.count,
      rawNodeName: entry.rawNodeName,
      isDirect: Boolean(entry.isDirect),
      isStaticExit: Boolean(entry.isStaticExit),
      isChainedDirectCard,
      sharePercent: Math.max(18, Math.round((entry.count / maxNodeCount) * 84)),
      x: cardX,
      y: box.y,
      width: cardW,
      height: box.height,
      centerY: box.centerY,
      active: focusedFlow !== null && entry.id === focusedFlow.nodeId,
    };
  });

  const appById = new Map(apps.map((c) => [c.id, c]));
  const ruleById = new Map(rules.map((c) => [c.id, c]));
  const relayById = new Map(relays.map((c) => [c.id, c]));
  const nodeById = new Map(nodes.map((c) => [c.id, c]));

  interface CanonicalEdgeGeometry {
    id: string;
    d: string;
    segment: CubicSegment;
    baseKind: StageWire['kind'];
    activeKind: StageWire['kind'];
  }

  const edgeGeometryMap = new Map<string, CanonicalEdgeGeometry>();
  const focusedEdgeKeys = new Set<string>();

  // If the user explicitly focused a stage card, reserve its canonical curve geometry first
  if (focusedFlow) {
    const activeAppCard = appById.get(focusedFlow.app.groupKey);
    const activeRuleCard = ruleById.get(focusedFlow.ruleId);
    const activeRelayCard =
      focusedFlow.hops.isChained && focusedFlow.relayId
        ? relayById.get(focusedFlow.relayId)
        : undefined;
    const activeNodeCard = nodeById.get(focusedFlow.nodeId);

    if (activeAppCard && activeRuleCard) {
      const ruleJoinY = activeRuleCard.centerY - 1;
      const key1 = `${activeAppCard.id}->${activeRuleCard.id}`;
      const w1 = makeCubicPath(
        activeAppCard.x + activeAppCard.width - 1,
        activeAppCard.centerY,
        activeRuleCard.x + 1,
        ruleJoinY,
        0.38,
      );
      focusedEdgeKeys.add(key1);
      edgeGeometryMap.set(key1, {
        id: key1,
        d: w1.d,
        segment: w1.segment,
        baseKind: 'inactive-muted',
        activeKind: 'active-app',
      });

      if (isChainedLayout && focusedFlow.hops.isChained && activeRelayCard && activeNodeCard) {
        const key2 = `${activeRuleCard.id}->${activeRelayCard.id}`;
        const key3 = `${activeRelayCard.id}->${activeNodeCard.id}`;
        const w2 = makeCubicPath(
          activeRuleCard.x + activeRuleCard.width - 1,
          ruleJoinY,
          activeRelayCard.x + 1,
          activeRelayCard.centerY,
          0.38,
        );
        const w3 = makeCubicPath(
          activeRelayCard.x + activeRelayCard.width - 1,
          activeRelayCard.centerY,
          activeNodeCard.x + 1,
          activeNodeCard.centerY,
          0.38,
        );
        focusedEdgeKeys.add(key2);
        focusedEdgeKeys.add(key3);
        edgeGeometryMap.set(key2, {
          id: key2,
          d: w2.d,
          segment: w2.segment,
          baseKind: 'inactive-strong',
          activeKind: 'active-relay',
        });
        edgeGeometryMap.set(key3, {
          id: key3,
          d: w3.d,
          segment: w3.segment,
          baseKind: 'inactive-strong',
          activeKind: 'active-node',
        });
      } else if (activeNodeCard) {
        const key2 = `${activeRuleCard.id}->${activeNodeCard.id}`;
        const w2 = makeCubicPath(
          activeRuleCard.x + activeRuleCard.width - 1,
          ruleJoinY,
          activeNodeCard.x + 1,
          activeNodeCard.centerY,
          0.38,
        );
        focusedEdgeKeys.add(key2);
        edgeGeometryMap.set(key2, {
          id: key2,
          d: w2.d,
          segment: w2.segment,
          baseKind: !activeNodeCard.isDirect ? 'inactive-strong' : 'inactive-muted',
          activeKind: 'active-node',
        });
      }
    }
  }

  // Build canonical wire geometry for all real flows represented on stage and resolve every staged flow's own route
  const flowRoutes: Record<string, StageFlowRoute> = {};

  for (const item of enriched) {
    const aCard = appById.get(item.app.groupKey);
    const rCard = ruleById.get(item.ruleId);
    const mCard = item.hops.isChained && item.relayId ? relayById.get(item.relayId) : undefined;
    const nCard = nodeById.get(item.nodeId);

    if (aCard && rCard) {
      const key = `${aCard.id}->${rCard.id}`;
      if (!edgeGeometryMap.has(key)) {
        const targetY = rCard.active ? rCard.centerY + 7 : rCard.centerY;
        const wire = makeCubicPath(aCard.x + aCard.width - 1, aCard.centerY, rCard.x + 1, targetY, 0.46);
        edgeGeometryMap.set(key, {
          id: key,
          d: wire.d,
          segment: wire.segment,
          baseKind: rCard.active ? 'inactive-rose' : 'inactive-muted',
          activeKind: 'active-app',
        });
      }
    }

    if (isChainedLayout && item.hops.isChained && rCard && mCard) {
      const key = `${rCard.id}->${mCard.id}`;
      if (!edgeGeometryMap.has(key)) {
        const startY = rCard.active ? rCard.centerY + 7 : rCard.centerY;
        const wire = makeCubicPath(rCard.x + rCard.width - 1, startY, mCard.x + 1, mCard.centerY, 0.46);
        edgeGeometryMap.set(key, {
          id: key,
          d: wire.d,
          segment: wire.segment,
          baseKind: !rCard.active ? 'inactive-strong' : 'inactive-muted',
          activeKind: 'active-relay',
        });
      }
      if (nCard) {
        const key2 = `${mCard.id}->${nCard.id}`;
        if (!edgeGeometryMap.has(key2)) {
          const targetY =
            nCard.active && mCard.centerY > nCard.centerY
              ? nCard.centerY + Math.min(14, nCard.height * 0.2)
              : nCard.centerY;
          const wire = makeCubicPath(mCard.x + mCard.width - 1, mCard.centerY, nCard.x + 1, targetY, 0.44);
          edgeGeometryMap.set(key2, {
            id: key2,
            d: wire.d,
            segment: wire.segment,
            baseKind: 'inactive-strong',
            activeKind: 'active-node',
          });
        }
      }

      if (aCard && nCard) {
        const edgeKeys = [`${aCard.id}->${rCard.id}`, `${rCard.id}->${mCard.id}`, `${mCard.id}->${nCard.id}`];
        const edges = edgeKeys.map((edgeKey) => edgeGeometryMap.get(edgeKey));
        if (edges.every((edge): edge is CanonicalEdgeGeometry => Boolean(edge))) {
          flowRoutes[item.conn.flowId] = {
            flowId: item.conn.flowId,
            isDirect: false,
            isChained: true,
            stationIds: [aCard.id, rCard.id, mCard.id, nCard.id],
            edgeKeys,
            wires: edges.map((edge, idx) => ({
              id: edge.id,
              d: edge.d,
              segment: edge.segment,
              kind: edge.activeKind,
              active: true,
              orderIndex: idx,
            })),
            segments: edges.map((edge) => edge.segment),
          };
        }
      }
    } else if (!item.hops.isChained && rCard && nCard) {
      const key = `${rCard.id}->${nCard.id}`;
      if (!edgeGeometryMap.has(key)) {
        const startY = rCard.active ? rCard.centerY + 7 : rCard.centerY;
        const targetY =
          !isChainedLayout && nCard.active && rCard.centerY > nCard.centerY
            ? nCard.centerY + Math.min(16, nCard.height * 0.22)
            : nCard.centerY;
        const wire = makeCubicPath(rCard.x + rCard.width - 1, startY, nCard.x + 1, targetY, 0.46);
        edgeGeometryMap.set(key, {
          id: key,
          d: wire.d,
          segment: wire.segment,
          baseKind: !nCard.isDirect && !rCard.active ? 'inactive-strong' : 'inactive-muted',
          activeKind: 'active-node',
        });
      }

      if (aCard) {
        const edgeKeys = [`${aCard.id}->${rCard.id}`, `${rCard.id}->${nCard.id}`];
        const edges = edgeKeys.map((edgeKey) => edgeGeometryMap.get(edgeKey));
        if (edges.every((edge): edge is CanonicalEdgeGeometry => Boolean(edge))) {
          flowRoutes[item.conn.flowId] = {
            flowId: item.conn.flowId,
            isDirect: item.hops.isDirect,
            isChained: false,
            stationIds: [aCard.id, rCard.id, nCard.id],
            edgeKeys,
            wires: edges.map((edge, idx) => ({
              id: edge.id,
              d: edge.d,
              segment: edge.segment,
              kind: edge.activeKind,
              active: true,
              orderIndex: idx,
            })),
            segments: edges.map((edge) => edge.segment),
          };
        }
      }
    }
  }

  const focusedRoute = focusedFlow ? flowRoutes[focusedFlow.conn.flowId] ?? null : null;
  const activeWires: StageWire[] = focusedRoute ? focusedRoute.wires : [];
  const activeSegments: CubicSegment[] = focusedRoute ? focusedRoute.segments : [];
  const activeStationIds: string[] = focusedRoute ? focusedRoute.stationIds : [];
  const activeFlowId: string | null = focusedRoute ? focusedRoute.flowId : null;

  const inactiveWires: StageWire[] = [];
  for (const edge of edgeGeometryMap.values()) {
    if (focusedEdgeKeys.has(edge.id) && focusedRoute) continue;
    inactiveWires.push({
      id: edge.id,
      d: edge.d,
      segment: edge.segment,
      kind: edge.baseKind,
      active: false,
    });
  }

  return {
    width,
    height,
    isChainedLayout,
    hasStaticExit,
    columnCaptions,
    apps,
    rules,
    relays,
    nodes,
    inactiveWires,
    activeWires,
    activeSegments,
    activeStationIds,
    activeFlowId,
    flowRoutes,
  };
}

export function readConnectionDownloadBytes(
  conn: { downloadBytes?: number; bytesDown?: number },
): number {
  const candidate =
    typeof conn.downloadBytes === 'number'
      ? conn.downloadBytes
      : typeof conn.bytesDown === 'number'
        ? conn.bytesDown
        : 0;
  return Number.isFinite(candidate) && candidate > 0 ? candidate : 0;
}

export function readConnectionUploadBytes(
  conn: { uploadBytes?: number; bytesUp?: number },
): number {
  const candidate =
    typeof conn.uploadBytes === 'number'
      ? conn.uploadBytes
      : typeof conn.bytesUp === 'number'
        ? conn.bytesUp
        : 0;
  return Number.isFinite(candidate) && candidate > 0 ? candidate : 0;
}

function readPositiveRateBps(value: number | undefined | null): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
}

/**
 * Determine whether a real connection has observed return (download) data:
 * downloadBytes / bytesDown has increased above baseline, OR throughputDownBps > 0.
 * Shared across all connection animations (Yellow, Black, Cocoa, and Crab).
 */
export function hasConnectionReturnData(
  conn: { downloadBytes?: number; bytesDown?: number; throughputDownBps?: number },
  baselineDownloadBytes = 0,
): boolean {
  const baseline =
    typeof baselineDownloadBytes === 'number' &&
    Number.isFinite(baselineDownloadBytes) &&
    baselineDownloadBytes >= 0
      ? baselineDownloadBytes
      : 0;
  const downBytes = readConnectionDownloadBytes(conn);
  const downRate = readPositiveRateBps(conn.throughputDownBps);
  return downBytes > baseline || downRate > 0;
}

/**
 * Determine whether a live connection is still transferring data in either direction:
 * downloadBytes/bytesDown or uploadBytes/bytesUp increased above baseline,
 * OR throughputDownBps > 0, OR throughputUpBps > 0.
 * Shared across all connection animations (Yellow, Black, Cocoa, and Crab).
 */
export function hasConnectionOngoingTransfer(
  conn: {
    downloadBytes?: number;
    bytesDown?: number;
    uploadBytes?: number;
    bytesUp?: number;
    throughputDownBps?: number;
    throughputUpBps?: number;
  },
  baselineDownloadBytes = 0,
  baselineUploadBytes = 0,
): boolean {
  const downBase =
    typeof baselineDownloadBytes === 'number' &&
    Number.isFinite(baselineDownloadBytes) &&
    baselineDownloadBytes >= 0
      ? baselineDownloadBytes
      : 0;
  const upBase =
    typeof baselineUploadBytes === 'number' &&
    Number.isFinite(baselineUploadBytes) &&
    baselineUploadBytes >= 0
      ? baselineUploadBytes
      : 0;
  const downBytes = readConnectionDownloadBytes(conn);
  const upBytes = readConnectionUploadBytes(conn);
  const downRate = readPositiveRateBps(conn.throughputDownBps);
  const upRate = readPositiveRateBps(conn.throughputUpBps);
  return downBytes > downBase || upBytes > upBase || downRate > 0 || upRate > 0;
}

const RATE_ZERO_HOLD_MIN_DT_MS = 250;
const SPEED_CHANGE_EPSILON = 0.005;

/**
 * Resolve the single-connection effective throughput (B/s) driving a stage animation leg:
 * - 'outbound': tracks upload or overall transfer speed (up + down when active; equals up
 *   when down is 0/absent and seamlessly uses active down when up is 0/absent).
 * - 'returning': tracks download speed (down when > 0, falling back to active up if
 *   download rate is temporarily 0 or absent).
 * - 'waiting': returns active download or upload rate (informational only; actor stays stationary).
 * Returns null when neither direction has an explicit or byte-delta rate yet.
 */
export function resolveStageDirectionalRateBps(
  phase: StageAnimationPhase,
  downBps: number | null,
  upBps: number | null,
): number | null {
  const d = validRateBps(downBps);
  const u = validRateBps(upBps);
  if (d === null && u === null) return null;
  const down = d ?? 0;
  const up = u ?? 0;
  if (phase === 'returning') {
    if (down > 0) return down;
    if (up > 0) return up;
    return 0;
  }
  if (phase === 'outbound') {
    return up + down;
  }
  if (down > 0) return down;
  if (up > 0) return up;
  return 0;
}

/**
 * Evaluate continuous progress and smoothed speed for a stage run at timestamp nowMs.
 * Uses exact closed-form integration from the run's last committed checkpoint so mid-leg
 * speed changes never teleport, skip progress, or reverse direction.
 */
export function evaluateStageRunMotion(
  run: Pick<
    StageAnimationRun,
    | 'phase'
    | 'phaseStartedAtMs'
    | 'stateAtMs'
    | 'phaseProgress'
    | 'speedMultiplier'
    | 'targetSpeedMultiplier'
    | 'effectiveRateBps'
    | 'reducedMotion'
    | 'segments'
  >,
  nowMs: number,
  options: { reducedMotion?: boolean } = {},
): StageRunMotionState {
  const reducedMotion = Boolean(options.reducedMotion || run.reducedMotion);
  const segCount = Math.max(1, run.segments.length);

  if (run.phase === 'waiting') {
    const targetSpeed = reducedMotion ? 1 : Math.max(0.01, run.targetSpeedMultiplier || 1);
    return {
      progress: 0,
      speedMultiplier: 0,
      segmentDurationMs: reducedMotion
        ? REDUCED_MOTION_LEG_DURATION_MS
        : Math.round(STAGE_BASE_SEGMENT_DURATION_MS / targetSpeed),
      effectiveRateBps: reducedMotion ? null : run.effectiveRateBps,
    };
  }

  if (!Number.isFinite(nowMs) || nowMs < run.phaseStartedAtMs) {
    const speed = reducedMotion ? 1 : Math.max(0.01, run.speedMultiplier || 1);
    return {
      progress: -1,
      speedMultiplier: speed,
      segmentDurationMs: reducedMotion
        ? REDUCED_MOTION_LEG_DURATION_MS
        : Math.round(STAGE_BASE_SEGMENT_DURATION_MS / speed),
      effectiveRateBps: reducedMotion ? null : run.effectiveRateBps,
    };
  }

  if (reducedMotion) {
    return {
      progress: (nowMs - run.phaseStartedAtMs) / REDUCED_MOTION_LEG_DURATION_MS,
      speedMultiplier: 1,
      segmentDurationMs: REDUCED_MOTION_LEG_DURATION_MS,
      effectiveRateBps: null,
    };
  }

  const baseLegMs = STAGE_BASE_SEGMENT_DURATION_MS * segCount;
  const anchorMs = Math.max(run.stateAtMs, run.phaseStartedAtMs);
  const dtMs = Math.max(0, nowMs - anchorMs);
  const integrated = integrateStageSpeedMotion(
    run.speedMultiplier,
    run.targetSpeedMultiplier,
    dtMs,
  );
  return {
    progress: run.phaseProgress + integrated.integratedBaseMs / baseLegMs,
    speedMultiplier: integrated.speedMultiplier,
    segmentDurationMs: Math.round(STAGE_BASE_SEGMENT_DURATION_MS / integrated.speedMultiplier),
    effectiveRateBps: run.effectiveRateBps,
  };
}

function commitStageRunMotion(run: StageAnimationRun, nowMs: number): void {
  if (run.phase === 'waiting' || run.reducedMotion) return;
  if (!Number.isFinite(nowMs) || nowMs <= run.phaseStartedAtMs) return;
  const anchorMs = Math.max(run.stateAtMs, run.phaseStartedAtMs);
  if (nowMs <= anchorMs) return;
  const motion = evaluateStageRunMotion(run, nowMs);
  run.phaseProgress = Math.max(run.phaseProgress, motion.progress);
  run.speedMultiplier = motion.speedMultiplier;
  run.stateAtMs = nowMs;
}

function syncRunTargetSpeed(
  run: StageAnimationRun,
  nowMs: number,
  options: { immediate?: boolean } = {},
): boolean {
  if (run.reducedMotion) {
    run.effectiveRateBps = null;
    run.speedMultiplier = 1;
    run.targetSpeedMultiplier = 1;
    run.outboundDurationMs = REDUCED_MOTION_LEG_DURATION_MS;
    run.returnDurationMs = REDUCED_MOTION_LEG_DURATION_MS;
    return false;
  }

  const segCount = Math.max(1, run.segments.length);
  const effectiveRate = resolveStageDirectionalRateBps(
    run.phase,
    run.resolvedDownBps,
    run.resolvedUpBps,
  );
  const nextTargetSpeed = getStageAnimationSpeedMultiplier(effectiveRate);
  const nextLegDurationMs = getStageAnimationLegDurationMs(segCount, effectiveRate);

  if (run.phase === 'waiting') {
    run.effectiveRateBps = effectiveRate;
    run.targetSpeedMultiplier = nextTargetSpeed;
    run.returnDurationMs = getStageAnimationLegDurationMs(
      segCount,
      resolveStageDirectionalRateBps('returning', run.resolvedDownBps, run.resolvedUpBps),
    );
    return false;
  }

  const speedChanged = Math.abs(nextTargetSpeed - run.targetSpeedMultiplier) > SPEED_CHANGE_EPSILON;
  const rateChanged = run.effectiveRateBps !== effectiveRate;

  if (options.immediate || nowMs <= run.phaseStartedAtMs) {
    run.speedMultiplier = nextTargetSpeed;
    run.targetSpeedMultiplier = nextTargetSpeed;
    run.effectiveRateBps = effectiveRate;
    if (run.phase === 'returning') {
      run.returnDurationMs = nextLegDurationMs;
    } else {
      run.outboundDurationMs = nextLegDurationMs;
    }
    return speedChanged;
  }

  if (!speedChanged) {
    if (rateChanged) {
      run.effectiveRateBps = effectiveRate;
    }
    return false;
  }

  commitStageRunMotion(run, nowMs);
  run.targetSpeedMultiplier = nextTargetSpeed;
  run.effectiveRateBps = effectiveRate;
  if (run.phase === 'returning') {
    run.returnDurationMs = nextLegDurationMs;
  } else {
    run.outboundDurationMs = nextLegDurationMs;
  }
  return true;
}

function beginReturnPhase(run: StageAnimationRun, startedAtMs: number): void {
  run.phase = 'returning';
  run.phaseStartedAtMs = startedAtMs;
  run.stateAtMs = startedAtMs;
  run.phaseProgress = 0;
  run.returnBaselineDownloadBytes = run.lastObservedDownloadBytes;
  run.returnBaselineUploadBytes = run.lastObservedUploadBytes;
  run.continueTransferring =
    !run.flowClosed && (run.lastThroughputDownBps > 0 || run.lastThroughputUpBps > 0);
  syncRunTargetSpeed(run, startedAtMs, { immediate: true });
}

function beginNextOutboundTrip(run: StageAnimationRun, startedAtMs: number): void {
  run.phase = 'outbound';
  run.tripCount += 1;
  run.phaseStartedAtMs = startedAtMs;
  run.stateAtMs = startedAtMs;
  run.phaseProgress = 0;
  run.baselineDownloadBytes = run.lastObservedDownloadBytes;
  run.returnBaselineDownloadBytes = run.lastObservedDownloadBytes;
  run.returnBaselineUploadBytes = run.lastObservedUploadBytes;
  run.returnReady = false;
  run.continueTransferring = false;
  syncRunTargetSpeed(run, startedAtMs, { immediate: true });
}

export function createStageAnimationQueue(): StageAnimationQueueState {
  return {
    initialized: false,
    nextRunId: 1,
    seenFlowIds: new Set(),
    runs: [],
  };
}

export function resetStageAnimationQueue(
  state: StageAnimationQueueState,
  options: { keepInitialized?: boolean } = {},
): void {
  state.seenFlowIds.clear();
  state.runs = [];
  state.initialized = Boolean(options.keepInitialized);
}

export function snapshotStageAnimationRuns(
  state: StageAnimationQueueState,
): StageAnimationRun[] {
  return state.runs.map((run) => ({ ...run }));
}

/**
 * Diff incoming real connections by flowId.
 * On first observation upon entering the page, all already-present flowIds are seeded into
 * seenFlowIds without triggering animations. Subsequent snapshots return only newly arrived flowIds.
 */
export function detectNewConnectionFlows(
  state: StageAnimationQueueState,
  connections: readonly MobileConnectionItem[],
  options: { ready?: boolean; visible?: boolean } = {},
): MobileConnectionItem[] {
  const ready = options.ready ?? true;
  const visible = options.visible ?? true;

  if (!state.initialized) {
    if (!ready && connections.length === 0) {
      return [];
    }
    for (const conn of connections) {
      if (conn.flowId) state.seenFlowIds.add(conn.flowId);
    }
    state.initialized = true;
    return [];
  }

  const freshWithIndex: Array<{ conn: MobileConnectionItem; index: number }> = [];
  for (let i = 0; i < connections.length; i += 1) {
    const conn = connections[i];
    if (!conn.flowId || state.seenFlowIds.has(conn.flowId)) continue;
    state.seenFlowIds.add(conn.flowId);
    freshWithIndex.push({ conn, index: i });
  }

  if (state.seenFlowIds.size > MAX_SEEN_FLOW_IDS) {
    const keepIds = new Set(connections.map((conn) => conn.flowId));
    for (const run of state.runs) {
      keepIds.add(run.flowId);
    }
    for (const id of state.seenFlowIds) {
      if (state.seenFlowIds.size <= MAX_SEEN_FLOW_IDS) break;
      if (!keepIds.has(id)) {
        state.seenFlowIds.delete(id);
      }
    }
  }

  if (!visible || freshWithIndex.length === 0) {
    return [];
  }

  // Sort oldest-to-newest within the same batch so when >8 arrive together,
  // pushing sequentially lets the oldest yield and keeps the newest 8 active.
  freshWithIndex.sort((a, b) => {
    const ta = validTimestampMs(a.conn.startedAtUnixMs);
    const tb = validTimestampMs(b.conn.startedAtUnixMs);
    if (ta !== null && tb !== null && ta !== tb) return ta - tb;
    return a.index - b.index;
  });

  return freshWithIndex.map((entry) => entry.conn);
}

/**
 * Enqueue outbound runs for newly detected real flows along each flow's own staged route.
 * Enforces the concurrency cap (default 8); when full, the oldest active run leaves immediately.
 * Even if return data is already present on first poll, the run always starts in 'outbound'
 * and completes its outbound leg before returning (never U-turns mid-way).
 */
export function enqueueStageAnimationRuns(
  state: StageAnimationQueueState,
  newFlows: readonly MobileConnectionItem[],
  flowRoutes: Readonly<Record<string, StageFlowRoute>>,
  nowMs: number,
  options: {
    maxConcurrent?: number;
    reducedMotion?: boolean;
    sameRouteStaggerMs?: number;
  } = {},
): StageAnimationRun[] {
  const maxConcurrent = Math.max(
    1,
    Math.floor(options.maxConcurrent ?? MAX_CONCURRENT_STAGE_ANIMATIONS),
  );
  const reducedMotion = Boolean(options.reducedMotion);
  const sameRouteStaggerMs = reducedMotion
    ? 0
    : Math.max(0, options.sameRouteStaggerMs ?? SAME_ROUTE_BATCH_STAGGER_MS);

  const stageable: Array<{ flow: MobileConnectionItem; route: StageFlowRoute }> = [];
  for (const flow of newFlows) {
    const route = flowRoutes[flow.flowId];
    if (!route || route.segments.length === 0) continue;
    if (state.runs.some((existing) => existing.flowId === flow.flowId)) continue;
    stageable.push({ flow, route });
  }

  if (stageable.length === 0) return [];

  const toSpawn =
    stageable.length > maxConcurrent
      ? stageable.slice(stageable.length - maxConcurrent)
      : stageable;

  const sameRouteCounts = new Map<string, number>();
  const added: StageAnimationRun[] = [];

  for (const { flow, route } of toSpawn) {
    while (state.runs.length >= maxConcurrent) {
      state.runs.shift();
    }
    const routeKey = route.stationIds.join('->');
    const sameRouteOrder = sameRouteCounts.get(routeKey) ?? 0;
    sameRouteCounts.set(routeKey, sameRouteOrder + 1);

    const startAt = nowMs + sameRouteOrder * sameRouteStaggerMs;
    const initialDownBytes = readConnectionDownloadBytes(flow);
    const initialUpBytes = readConnectionUploadBytes(flow);
    const explicitDown = validRateBps(flow.throughputDownBps);
    const explicitUp = validRateBps(flow.throughputUpBps);
    const initialDownRate = readPositiveRateBps(flow.throughputDownBps);
    const initialUpRate = readPositiveRateBps(flow.throughputUpBps);
    const outboundRate = resolveStageDirectionalRateBps('outbound', explicitDown, explicitUp);
    const returnRate = resolveStageDirectionalRateBps('returning', explicitDown, explicitUp);
    const initialSpeedMultiplier = reducedMotion
      ? 1
      : getStageAnimationSpeedMultiplier(outboundRate);
    const outboundDurationMs = reducedMotion
      ? REDUCED_MOTION_LEG_DURATION_MS
      : getStageAnimationLegDurationMs(route.segments.length, outboundRate);
    const returnDurationMs = reducedMotion
      ? REDUCED_MOTION_LEG_DURATION_MS
      : getStageAnimationLegDurationMs(route.segments.length, returnRate);
    const returnReady = hasConnectionReturnData(flow, 0);

    const run: StageAnimationRun = {
      runId: state.nextRunId++,
      flowId: route.flowId,
      phase: 'outbound',
      tripCount: 1,
      phaseStartedAtMs: startAt,
      startedAtMs: startAt,
      reducedMotion,
      stateAtMs: startAt,
      phaseProgress: 0,
      speedMultiplier: initialSpeedMultiplier,
      targetSpeedMultiplier: initialSpeedMultiplier,
      effectiveRateBps: reducedMotion ? null : outboundRate,
      outboundDurationMs,
      returnDurationMs,
      baselineDownloadBytes: 0,
      lastObservedDownloadBytes: initialDownBytes,
      lastObservedUploadBytes: initialUpBytes,
      returnBaselineDownloadBytes: initialDownBytes,
      returnBaselineUploadBytes: initialUpBytes,
      lastThroughputDownBps: initialDownRate,
      lastThroughputUpBps: initialUpRate,
      lastDownSampleAtMs: nowMs,
      lastUpSampleAtMs: nowMs,
      lastSampledDownloadBytes: initialDownBytes,
      lastSampledUploadBytes: initialUpBytes,
      estimatedDownBps: null,
      estimatedUpBps: null,
      resolvedDownBps: explicitDown,
      resolvedUpBps: explicitUp,
      returnReady,
      continueTransferring: false,
      flowClosed: false,
      isDirect: route.isDirect,
      isChained: route.isChained,
      stationIds: [...route.stationIds],
      edgeKeys: [...route.edgeKeys],
      segments: [...route.segments],
      wires: [...route.wires],
    };
    state.runs.push(run);
    added.push(run);
  }

  return added;
}

/**
 * Reconcile active runs against the latest real connection snapshot.
 * - Detects return data per flowId (downloadBytes/bytesDown increase above current trip baseline or throughputDownBps > 0).
 * - If a run is still in 'outbound', latches returnReady = true WITHOUT turning around mid-way.
 * - If a run is in 'waiting' at the destination, immediately begins 'returning' along the same route.
 * - If a run is in 'returning', tracks whether the connection is still actively transferring data
 *   (downloadBytes/bytesDown or uploadBytes/bytesUp continuing to increase, or throughputDownBps/throughputUpBps > 0)
 *   so return completion starts another outbound trip along the same route instead of departing early.
 * - If a waiting flow closed without ever receiving return data, cleans it up without faking a return.
 */
export function reconcileStageAnimationRuns(
  state: StageAnimationQueueState,
  connections: readonly MobileConnectionItem[],
  nowMs: number,
): boolean {
  if (state.runs.length === 0) return false;

  const connByFlowId = new Map<string, MobileConnectionItem>();
  for (const conn of connections) {
    if (conn.flowId) connByFlowId.set(conn.flowId, conn);
  }

  let changed = false;
  const nextRuns: StageAnimationRun[] = [];

  for (const run of state.runs) {
    const conn = connByFlowId.get(run.flowId);
    if (conn) {
      if (run.flowClosed) {
        run.flowClosed = false;
        changed = true;
      }
      const downBytes = readConnectionDownloadBytes(conn);
      const upBytes = readConnectionUploadBytes(conn);
      const explicitDown = validRateBps(conn.throughputDownBps);
      const explicitUp = validRateBps(conn.throughputUpBps);
      const downRate = readPositiveRateBps(conn.throughputDownBps);
      const upRate = readPositiveRateBps(conn.throughputUpBps);
      const bytesGrewThisSample =
        downBytes > run.lastObservedDownloadBytes || upBytes > run.lastObservedUploadBytes;
      const prevHadPositiveRate = run.lastThroughputDownBps > 0 || run.lastThroughputUpBps > 0;
      const hasPositiveRate = downRate > 0 || upRate > 0;
      const downRateExplicitZero = conn.throughputDownBps === 0;
      const upRateExplicitZero = conn.throughputUpBps === 0;
      const ratesExplicitlyZero =
        (downRateExplicitZero || conn.throughputDownBps === undefined) &&
        (upRateExplicitZero || conn.throughputUpBps === undefined) &&
        (downRateExplicitZero || upRateExplicitZero);

      if (explicitDown !== null) {
        run.estimatedDownBps = null;
        run.lastSampledDownloadBytes = downBytes;
        run.lastDownSampleAtMs = nowMs;
      } else {
        const dtDown = nowMs - run.lastDownSampleAtMs;
        if (dtDown > 0) {
          const deltaDown =
            downBytes >= run.lastSampledDownloadBytes ? downBytes - run.lastSampledDownloadBytes : 0;
          if (deltaDown > 0) {
            run.estimatedDownBps = Math.round((deltaDown * 1000) / dtDown);
            run.lastSampledDownloadBytes = downBytes;
            run.lastDownSampleAtMs = nowMs;
          } else if (dtDown >= RATE_ZERO_HOLD_MIN_DT_MS) {
            run.estimatedDownBps = 0;
            run.lastSampledDownloadBytes = downBytes;
            run.lastDownSampleAtMs = nowMs;
          }
        } else if (downBytes > run.lastSampledDownloadBytes) {
          run.lastSampledDownloadBytes = downBytes;
        }
      }

      if (explicitUp !== null) {
        run.estimatedUpBps = null;
        run.lastSampledUploadBytes = upBytes;
        run.lastUpSampleAtMs = nowMs;
      } else {
        const dtUp = nowMs - run.lastUpSampleAtMs;
        if (dtUp > 0) {
          const deltaUp =
            upBytes >= run.lastSampledUploadBytes ? upBytes - run.lastSampledUploadBytes : 0;
          if (deltaUp > 0) {
            run.estimatedUpBps = Math.round((deltaUp * 1000) / dtUp);
            run.lastSampledUploadBytes = upBytes;
            run.lastUpSampleAtMs = nowMs;
          } else if (dtUp >= RATE_ZERO_HOLD_MIN_DT_MS) {
            run.estimatedUpBps = 0;
            run.lastSampledUploadBytes = upBytes;
            run.lastUpSampleAtMs = nowMs;
          }
        } else if (upBytes > run.lastSampledUploadBytes) {
          run.lastSampledUploadBytes = upBytes;
        }
      }

      run.resolvedDownBps = explicitDown !== null ? explicitDown : run.estimatedDownBps;
      run.resolvedUpBps = explicitUp !== null ? explicitUp : run.estimatedUpBps;

      if (downBytes > run.lastObservedDownloadBytes) {
        run.lastObservedDownloadBytes = downBytes;
      }
      if (upBytes > run.lastObservedUploadBytes) {
        run.lastObservedUploadBytes = upBytes;
      }
      run.lastThroughputDownBps = downRate;
      run.lastThroughputUpBps = upRate;

      let transitionedToReturn = false;
      if (run.phase === 'returning') {
        let nextContinue = run.continueTransferring;
        if (bytesGrewThisSample || hasPositiveRate) {
          nextContinue = true;
        } else if (ratesExplicitlyZero && prevHadPositiveRate) {
          nextContinue = false;
          run.returnBaselineDownloadBytes = run.lastObservedDownloadBytes;
          run.returnBaselineUploadBytes = run.lastObservedUploadBytes;
        } else {
          nextContinue = hasConnectionOngoingTransfer(
            conn,
            run.returnBaselineDownloadBytes,
            run.returnBaselineUploadBytes,
          );
        }
        if (nextContinue !== run.continueTransferring) {
          run.continueTransferring = nextContinue;
          changed = true;
        }
      } else if (!run.returnReady && hasConnectionReturnData(conn, run.baselineDownloadBytes)) {
        run.returnReady = true;
        changed = true;
        if (run.phase === 'waiting') {
          beginReturnPhase(run, nowMs);
          transitionedToReturn = true;
        }
      }

      if (!transitionedToReturn && syncRunTargetSpeed(run, nowMs)) {
        changed = true;
      }
      nextRuns.push(run);
    } else {
      if (!run.flowClosed) {
        run.flowClosed = true;
        changed = true;
      }
      if (run.continueTransferring) {
        run.continueTransferring = false;
        changed = true;
      }
      run.lastThroughputDownBps = 0;
      run.lastThroughputUpBps = 0;
      if (run.phase === 'waiting' && !run.returnReady) {
        // Flow closed without ever returning data; remove cleanly without faking a return trip.
        changed = true;
        continue;
      }
      nextRuns.push(run);
    }
  }

  state.runs = nextRuns;
  return changed;
}

/**
 * Advance time-based phase transitions for active runs:
 * - 'outbound' completed -> 'returning' (if returnReady), removed (if flowClosed without data), or 'waiting' at destination.
 * - 'waiting' -> never expires on a timer; stays at destination until returnReady or flowClosed.
 * - 'returning' completed -> starts another 'outbound' trip along the same route when the connection is
 *   still alive and actively transferring data (download/upload continuing); otherwise departs cleanly.
 */
export function advanceStageAnimationRuns(
  state: StageAnimationQueueState,
  nowMs: number,
  options: { reducedMotion?: boolean } = {},
): boolean {
  if (state.runs.length === 0) return false;

  let changed = false;
  const nextRuns: StageAnimationRun[] = [];

  for (const run of state.runs) {
    const isReduced = Boolean(options.reducedMotion || run.reducedMotion);
    if (run.phase === 'outbound') {
      const motion = evaluateStageRunMotion(run, nowMs, { reducedMotion: isReduced });
      if (motion.progress >= 1) {
        changed = true;
        let transitionAtMs = nowMs;
        if (isReduced) {
          const endMs = run.phaseStartedAtMs + REDUCED_MOTION_LEG_DURATION_MS;
          transitionAtMs = nowMs - endMs <= 120 ? endMs : nowMs;
        } else {
          const segCount = Math.max(1, run.segments.length);
          const baseLegMs = STAGE_BASE_SEGMENT_DURATION_MS * segCount;
          const anchorMs = Math.max(run.stateAtMs, run.phaseStartedAtMs);
          const neededBaseMs = Math.max(0, 1 - run.phaseProgress) * baseLegMs;
          const crossDt = solveStageSpeedCrossingDtMs(
            neededBaseMs,
            run.speedMultiplier,
            run.targetSpeedMultiplier,
            Math.max(0, nowMs - anchorMs),
          );
          if (crossDt !== null) {
            const endMs = anchorMs + crossDt;
            transitionAtMs = nowMs - endMs <= 120 ? endMs : nowMs;
          }
        }
        if (run.returnReady) {
          beginReturnPhase(run, transitionAtMs);
          nextRuns.push(run);
        } else if (run.flowClosed) {
          // Flow disappeared before any return data arrived; finish cleanly upon arrival.
          continue;
        } else {
          run.phase = 'waiting';
          run.phaseStartedAtMs = transitionAtMs;
          run.stateAtMs = transitionAtMs;
          run.phaseProgress = 0;
          run.speedMultiplier = 0;
          nextRuns.push(run);
        }
      } else {
        nextRuns.push(run);
      }
    } else if (run.phase === 'waiting') {
      if (run.returnReady) {
        beginReturnPhase(run, nowMs);
        changed = true;
        nextRuns.push(run);
      } else if (run.flowClosed) {
        changed = true;
        continue;
      } else {
        nextRuns.push(run);
      }
    } else {
      const motion = evaluateStageRunMotion(run, nowMs, { reducedMotion: isReduced });
      if (motion.progress >= 1) {
        changed = true;
        if (!run.flowClosed && run.continueTransferring) {
          let transitionAtMs = nowMs;
          if (isReduced) {
            const endMs = run.phaseStartedAtMs + REDUCED_MOTION_LEG_DURATION_MS;
            transitionAtMs = nowMs - endMs <= 120 ? endMs : nowMs;
          } else {
            const segCount = Math.max(1, run.segments.length);
            const baseLegMs = STAGE_BASE_SEGMENT_DURATION_MS * segCount;
            const anchorMs = Math.max(run.stateAtMs, run.phaseStartedAtMs);
            const neededBaseMs = Math.max(0, 1 - run.phaseProgress) * baseLegMs;
            const crossDt = solveStageSpeedCrossingDtMs(
              neededBaseMs,
              run.speedMultiplier,
              run.targetSpeedMultiplier,
              Math.max(0, nowMs - anchorMs),
            );
            if (crossDt !== null) {
              const endMs = anchorMs + crossDt;
              transitionAtMs = nowMs - endMs <= 120 ? endMs : nowMs;
            }
          }
          beginNextOutboundTrip(run, transitionAtMs);
          nextRuns.push(run);
        }
        continue;
      }
      nextRuns.push(run);
    }
  }

  state.runs = nextRuns;
  return changed;
}

export function completeStageAnimationRuns(
  state: StageAnimationQueueState,
  completedRunIds: readonly number[],
): boolean {
  if (completedRunIds.length === 0 || state.runs.length === 0) return false;
  const completedSet = new Set(completedRunIds);
  const before = state.runs.length;
  state.runs = state.runs.filter((run) => !completedSet.has(run.runId));
  return state.runs.length !== before;
}

/**
 * Resolve a running/waiting actor's live wire geometry against the current stage model.
 * Uses model.flowRoutes[flowId] when the flow is still active; if a short-lived flow closed
 * mid-run while all of its station cards remain on stage, rebuilds live segments between those
 * cards; returns null if any station card left the stage so the run departs cleanly.
 */
export function resolveLiveRunRoute(
  run: StageAnimationRun,
  model: ConnectionsStageModel,
): {
  segments: CubicSegment[];
  stationIds: string[];
  edgeKeys: string[];
  wires: StageWire[];
} | null {
  const staged = model.flowRoutes[run.flowId];
  if (staged && staged.segments.length > 0) {
    return {
      segments: staged.segments,
      stationIds: staged.stationIds,
      edgeKeys: staged.edgeKeys,
      wires: staged.wires,
    };
  }

  const cardById = new Map<string, StageColumnCard>();
  for (const c of model.apps) cardById.set(c.id, c);
  for (const c of model.rules) cardById.set(c.id, c);
  for (const c of model.relays) cardById.set(c.id, c);
  for (const c of model.nodes) cardById.set(c.id, c);

  const cards: StageColumnCard[] = [];
  for (const id of run.stationIds) {
    const card = cardById.get(id);
    if (!card) return null;
    cards.push(card);
  }
  if (cards.length < 2) return null;

  const existingWireById = new Map<string, StageWire>();
  for (const w of model.inactiveWires) existingWireById.set(w.id, w);
  for (const w of model.activeWires) existingWireById.set(w.id, w);

  const segments: CubicSegment[] = [];
  const edgeKeys: string[] = [];
  const wires: StageWire[] = [];

  for (let i = 0; i < cards.length - 1; i += 1) {
    const from = cards[i];
    const to = cards[i + 1];
    const key = `${from.id}->${to.id}`;
    const existing = existingWireById.get(key);
    const kind: StageWire['kind'] =
      from.column === 'app'
        ? 'active-app'
        : to.column === 'relay'
          ? 'active-relay'
          : 'active-node';

    if (existing) {
      segments.push(existing.segment);
      edgeKeys.push(key);
      wires.push({
        id: key,
        d: existing.d,
        segment: existing.segment,
        kind,
        active: true,
        orderIndex: i,
      });
    } else {
      const built = makeCubicPath(
        from.x + from.width - 1,
        from.centerY,
        to.x + 1,
        to.centerY,
        0.44,
      );
      segments.push(built.segment);
      edgeKeys.push(key);
      wires.push({
        id: key,
        d: built.d,
        segment: built.segment,
        kind,
        active: true,
        orderIndex: i,
      });
    }
  }

  return {
    segments,
    stationIds: run.stationIds,
    edgeKeys,
    wires,
  };
}

function compareTimestampsDesc(a: number | null, b: number | null): number {
  if (a !== null && b !== null) {
    if (b !== a) return b - a;
    return 0;
  }
  if (a !== null) return -1;
  if (b !== null) return 1;
  return 0;
}

function compareDownRates(
  a: number | null,
  b: number | null,
  direction: ConnectionTrafficDirection,
): number {
  if (a !== null && b !== null) {
    if (a !== b) return direction === 'asc' ? a - b : b - a;
    return 0;
  }
  if (a !== null) return -1;
  if (b !== null) return 1;
  return 0;
}

function compareConnectionLatest(a: MobileConnectionItem, b: MobileConnectionItem): number {
  const timeCmp = compareTimestampsDesc(
    validTimestampMs(a.startedAtUnixMs),
    validTimestampMs(b.startedAtUnixMs),
  );
  if (timeCmp !== 0) return timeCmp;
  if (a.durationSec !== b.durationSec) return a.durationSec - b.durationSec;
  const scoreDiff = connectionActivityScore(b) - connectionActivityScore(a);
  if (scoreDiff !== 0) return scoreDiff;
  return a.flowId.localeCompare(b.flowId);
}

/**
 * Sort individual connection requests.
 * - latest: newest start timestamp first (fallback shorter duration when timestamps absent)
 * - count: every row represents 1 connection; never fabricates differing counts
 * - traffic: current download throughput Bps (desc or asc), never cumulative downloadBytes
 */
export function sortConnectionItems(
  connections: readonly MobileConnectionItem[],
  sortMode: ConnectionSortMode = 'latest',
  trafficDirection: ConnectionTrafficDirection = 'desc',
): MobileConnectionItem[] {
  const list = [...connections];
  if (sortMode === 'traffic') {
    return list.sort((a, b) => {
      const rateCmp = compareDownRates(
        validRateBps(a.throughputDownBps),
        validRateBps(b.throughputDownBps),
        trafficDirection,
      );
      if (rateCmp !== 0) return rateCmp;
      return compareConnectionLatest(a, b);
    });
  }
  return list.sort(compareConnectionLatest);
}

interface SortableAggregateMetrics {
  label: string;
  count: number;
  downBps: number | null;
  latestStartedAtUnixMs: number | null;
  minDurationSec: number;
}

function compareAggregates(
  a: SortableAggregateMetrics,
  b: SortableAggregateMetrics,
  sortMode: ConnectionSortMode,
  trafficDirection: ConnectionTrafficDirection,
): number {
  if (sortMode === 'count') {
    if (b.count !== a.count) return b.count - a.count;
    const timeCmp = compareTimestampsDesc(a.latestStartedAtUnixMs, b.latestStartedAtUnixMs);
    if (timeCmp !== 0) return timeCmp;
    const rateCmp = compareDownRates(a.downBps, b.downBps, 'desc');
    if (rateCmp !== 0) return rateCmp;
    return a.label.localeCompare(b.label);
  }
  if (sortMode === 'traffic') {
    const rateCmp = compareDownRates(a.downBps, b.downBps, trafficDirection);
    if (rateCmp !== 0) return rateCmp;
    const timeCmp = compareTimestampsDesc(a.latestStartedAtUnixMs, b.latestStartedAtUnixMs);
    if (timeCmp !== 0) return timeCmp;
    if (b.count !== a.count) return b.count - a.count;
    return a.label.localeCompare(b.label);
  }
  // Default: 'latest'
  const timeCmp = compareTimestampsDesc(a.latestStartedAtUnixMs, b.latestStartedAtUnixMs);
  if (timeCmp !== 0) return timeCmp;
  if (a.minDurationSec !== b.minDurationSec) return a.minDurationSec - b.minDurationSec;
  if (b.count !== a.count) return b.count - a.count;
  const rateCmp = compareDownRates(a.downBps, b.downBps, 'desc');
  if (rateCmp !== 0) return rateCmp;
  return a.label.localeCompare(b.label);
}

export function buildAppConnectionSummaries(
  connections: readonly MobileConnectionItem[],
  sortMode: ConnectionSortMode = 'latest',
  trafficDirection: ConnectionTrafficDirection = 'desc',
): ConnectionAppSummary[] {
  interface MutableSummary {
    groupKey: string;
    label: string;
    iconId: AppIconId | null;
    hasProcessName: boolean;
    hosts: Set<string>;
    downSum: number;
    upSum: number;
    hasDown: boolean;
    hasUp: boolean;
    totalBytes: number;
    latestStartedAtUnixMs: number | null;
    minDurationSec: number;
    items: MobileConnectionItem[];
  }

  const map = new Map<string, MutableSummary>();

  for (const conn of connections) {
    const identity = resolveConnectionAppIdentity(conn);
    const cleanHost = conn.host.trim();
    const startedAt = validTimestampMs(conn.startedAtUnixMs);
    let entry = map.get(identity.groupKey);
    if (!entry) {
      entry = {
        groupKey: identity.groupKey,
        label: identity.stageLabel,
        iconId: identity.stageIconId ?? identity.cardIconId ?? null,
        hasProcessName: Boolean(identity.processLabel),
        hosts: new Set(),
        downSum: 0,
        upSum: 0,
        hasDown: false,
        hasUp: false,
        totalBytes: 0,
        latestStartedAtUnixMs: null,
        minDurationSec: Number.POSITIVE_INFINITY,
        items: [],
      };
      map.set(identity.groupKey, entry);
    }

    entry.items.push(conn);
    entry.totalBytes += (conn.downloadBytes || 0) + (conn.uploadBytes || 0);
    if (conn.durationSec < entry.minDurationSec) {
      entry.minDurationSec = conn.durationSec;
    }
    if (startedAt !== null && (entry.latestStartedAtUnixMs === null || startedAt > entry.latestStartedAtUnixMs)) {
      entry.latestStartedAtUnixMs = startedAt;
    }
    if (!entry.iconId && (identity.stageIconId || identity.cardIconId)) {
      entry.iconId = identity.stageIconId ?? identity.cardIconId;
    }
    if (cleanHost) entry.hosts.add(cleanHost);
    const downRate = validRateBps(conn.throughputDownBps);
    if (downRate !== null) {
      entry.downSum += downRate;
      entry.hasDown = true;
    }
    const upRate = validRateBps(conn.throughputUpBps);
    if (upRate !== null) {
      entry.upSum += upRate;
      entry.hasUp = true;
    }
  }

  for (const entry of map.values()) {
    if (!entry.hasProcessName && entry.hosts.size === 1) {
      const onlyHost = Array.from(entry.hosts)[0];
      if (onlyHost) entry.label = onlyHost.replace(/^www\./i, '');
    }
  }

  return Array.from(map.values())
    .map((entry) => ({
      groupKey: entry.groupKey,
      label: entry.label,
      iconId: entry.iconId,
      count: entry.items.length,
      downBps: entry.hasDown ? entry.downSum : null,
      upBps: entry.hasUp ? entry.upSum : null,
      totalBytes: entry.totalBytes,
      latestStartedAtUnixMs: entry.latestStartedAtUnixMs,
      minDurationSec: entry.minDurationSec,
      items: sortConnectionItems(entry.items, sortMode, trafficDirection),
    }))
    .sort((a, b) => compareAggregates(a, b, sortMode, trafficDirection))
    .map(({ minDurationSec: _minDurationSec, ...summary }) => summary);
}

export function buildRuleConnectionSummaries(
  connections: readonly MobileConnectionItem[],
  sortMode: ConnectionSortMode = 'latest',
  trafficDirection: ConnectionTrafficDirection = 'desc',
): ConnectionRuleSummary[] {
  interface MutableRuleSummary {
    ruleKey: string;
    label: string;
    downSum: number;
    upSum: number;
    hasDown: boolean;
    hasUp: boolean;
    totalBytes: number;
    latestStartedAtUnixMs: number | null;
    minDurationSec: number;
    items: MobileConnectionItem[];
  }

  const map = new Map<string, MutableRuleSummary>();

  for (const conn of connections) {
    const { ruleKey, label } = resolveConnectionRuleIdentity(conn);
    const startedAt = validTimestampMs(conn.startedAtUnixMs);
    let entry = map.get(ruleKey);
    if (!entry) {
      entry = {
        ruleKey,
        label,
        downSum: 0,
        upSum: 0,
        hasDown: false,
        hasUp: false,
        totalBytes: 0,
        latestStartedAtUnixMs: null,
        minDurationSec: Number.POSITIVE_INFINITY,
        items: [],
      };
      map.set(ruleKey, entry);
    }

    entry.items.push(conn);
    entry.totalBytes += (conn.downloadBytes || 0) + (conn.uploadBytes || 0);
    if (conn.durationSec < entry.minDurationSec) {
      entry.minDurationSec = conn.durationSec;
    }
    if (startedAt !== null && (entry.latestStartedAtUnixMs === null || startedAt > entry.latestStartedAtUnixMs)) {
      entry.latestStartedAtUnixMs = startedAt;
    }
    const downRate = validRateBps(conn.throughputDownBps);
    if (downRate !== null) {
      entry.downSum += downRate;
      entry.hasDown = true;
    }
    const upRate = validRateBps(conn.throughputUpBps);
    if (upRate !== null) {
      entry.upSum += upRate;
      entry.hasUp = true;
    }
  }

  return Array.from(map.values())
    .map((entry) => ({
      ruleKey: entry.ruleKey,
      label: entry.label,
      count: entry.items.length,
      downBps: entry.hasDown ? entry.downSum : null,
      upBps: entry.hasUp ? entry.upSum : null,
      totalBytes: entry.totalBytes,
      latestStartedAtUnixMs: entry.latestStartedAtUnixMs,
      minDurationSec: entry.minDurationSec,
      items: sortConnectionItems(entry.items, sortMode, trafficDirection),
    }))
    .sort((a, b) => compareAggregates(a, b, sortMode, trafficDirection))
    .map(({ minDurationSec: _minDurationSec, ...summary }) => summary);
}

export function filterConnectionsByAppKey(
  connections: readonly MobileConnectionItem[],
  appKey: string,
  sortMode: ConnectionSortMode = 'latest',
  trafficDirection: ConnectionTrafficDirection = 'desc',
): MobileConnectionItem[] {
  const target = appKey.trim();
  if (!target) return [];
  return sortConnectionItems(
    connections.filter((conn) => resolveConnectionAppIdentity(conn).groupKey === target),
    sortMode,
    trafficDirection,
  );
}

export function filterConnectionsByRuleKey(
  connections: readonly MobileConnectionItem[],
  ruleKey: string,
  sortMode: ConnectionSortMode = 'latest',
  trafficDirection: ConnectionTrafficDirection = 'desc',
): MobileConnectionItem[] {
  const target = ruleKey.trim();
  if (!target) return [];
  return sortConnectionItems(
    connections.filter((conn) => resolveConnectionRuleIdentity(conn).ruleKey === target),
    sortMode,
    trafficDirection,
  );
}

/**
 * Unaggregated single-request list ordered by the selected sort mode.
 */
export function buildConnectionsByRequest(
  connections: readonly MobileConnectionItem[],
  sortMode: ConnectionSortMode = 'latest',
  trafficDirection: ConnectionTrafficDirection = 'desc',
): MobileConnectionItem[] {
  return sortConnectionItems(connections, sortMode, trafficDirection);
}
