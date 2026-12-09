import type { MobileConnectionItem } from './demo-data';
import {
  getStageAnimationLegDurationMs,
  getStageAnimationSegmentDurationMs,
  getStageAnimationSpeedMultiplier,
  REDUCED_MOTION_LEG_DURATION_MS,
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
  /** Logical station ID when card.id is scoped to a specific rule band (e.g. "node:香港 01"). */
  canonicalId?: string;
  /** Rule band ID owning this card in rule-banded layout mode. */
  bandRuleId?: string;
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
  x: number;
  y: number;
  width: number;
  height: number;
  centerY: number;
  active: boolean;
}

export const STAGE_ROUTE_PALETTE: readonly string[] = [
  '#D96B43', // Terracotta Coral
  '#2589D8', // Cobalt Sky
  '#1E9E7A', // Emerald Teal
  '#8E63D9', // Royal Violet
  '#CF9118', // Ochre Gold
  '#D04E8A', // Berry Rose
  '#0E9AA7', // Ocean Cyan
  '#639B37', // Meadow Olive
  '#4F68D8', // Periwinkle Indigo
  '#C4625A', // Clay Brick
  '#B07A2E', // Bronze Amber
  '#3A93A8', // Slate Teal
];

export interface StageWire {
  id: string;
  d: string;
  segment: CubicSegment;
  kind: 'inactive-rose' | 'inactive-muted' | 'inactive-strong' | 'active-app' | 'active-relay' | 'active-node';
  active: boolean;
  orderIndex?: number;
  /** End-to-end traceable color shared across App -> Rule -> [Relay ->] Node. */
  color?: string;
  /** Canonical full route or branch key for this wire. */
  routeKey?: string;
  /** Canonical edge key ("fromId->toId") between two stage cards. */
  edgeKey?: string;
  /** Parallel lane index when multiple routes share the same card-to-card edge. */
  laneIndex?: number;
  /** Total parallel lanes sharing the same card-to-card edge. */
  laneCount?: number;
  /** Number of flows represented by this wire. */
  flowCount?: number;
  /** Rule band ID owning this wire in rule-banded layout mode. */
  bandRuleId?: string;
}

export interface StageFlowRoute {
  flowId: string;
  routeKey: string;
  color: string;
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

export interface ActiveRouteWireEntry {
  /** Unique key per active route + edge so parallel active routes never overwrite each other. */
  pathKey: string;
  /** Canonical edge key ("fromId->toId") for DOM / contract matching. */
  edgeKey: string;
  routeKey: string;
  color: string;
  wire: StageWire;
  runIds: number[];
}

export interface ActiveRunRouteLayout {
  runId: number;
  flowId: string;
  routeKey: string;
  color: string;
  stationIds: string[];
  edgeKeys: string[];
  pathKeys: string[];
  wires: StageWire[];
  segments: CubicSegment[];
}

export interface ActiveRunsLayoutResult {
  byRunId: Map<number, ActiveRunRouteLayout>;
  wires: ActiveRouteWireEntry[];
  activeEdgeKeys: Set<string>;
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
  /** Locked speed multiplier (relative to 1200ms/segment baseline) fixed when the current trip departed. */
  speedMultiplier: number;
  /** Locked per-segment duration (ms) fixed when the current trip departed. */
  lockedSegmentDurationMs: number;
  /** Single-connection rate (B/s) sampled when the current trip departed, or null if unknown / reduced-motion. */
  effectiveRateBps: number | null;
  /** Locked duration (ms) for the outbound leg of the current trip. */
  outboundDurationMs: number;
  /** Locked duration (ms) for the return leg of the current trip (matches outboundDurationMs). */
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
  /** True when multi-rule tall stages group each rule with its local apps & exit nodes into non-crossing bands. */
  isRuleBanded: boolean;
  hasStaticExit: boolean;
  columnCaptions: Array<{ label: string; left: number; width: number }>;
  apps: StageColumnCard[];
  rules: StageColumnCard[];
  relays: StageColumnCard[];
  nodes: StageColumnCard[];
  /** Quiet deduplicated topology edges rendered behind active/focused routes. */
  backgroundWires: StageWire[];
  /** Traceable static route wires rendered when no run or card focus is active. */
  inactiveWires: StageWire[];
  activeWires: StageWire[];
  activeSegments: CubicSegment[];
  activeStationIds: string[];
  activeFlowId: string | null;
  /** Total number of distinct station-to-station routes represented on stage. */
  routeCount: number;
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

function hashRouteKey(key: string): number {
  let h = 2166136261;
  for (let i = 0; i < key.length; i += 1) {
    h ^= key.charCodeAt(i);
    h = Math.imul(h, 16777619) >>> 0;
  }
  return h;
}

export function pickRoutePaletteColor(key: string, used?: ReadonlySet<string>): string {
  const n = STAGE_ROUTE_PALETTE.length;
  const base = hashRouteKey(key) % n;
  if (!used || used.size >= n) {
    return STAGE_ROUTE_PALETTE[base];
  }
  for (let offset = 0; offset < n; offset += 1) {
    const candidate = STAGE_ROUTE_PALETTE[(base + offset) % n];
    if (!used.has(candidate)) return candidate;
  }
  return STAGE_ROUTE_PALETTE[base];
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

function makeTrackedCubicPath(
  x0: number,
  y0: number,
  x3: number,
  y3: number,
  trackFraction = 0.48,
): {
  d: string;
  segment: CubicSegment;
} {
  const dx = x3 - x0;
  const dy = Math.abs(y3 - y0);
  const u = Math.max(0.14, Math.min(0.86, trackFraction));
  const flatC1x = x0 + dx * 0.44;
  const flatC2x = x3 - dx * 0.44;
  const trackedX = x0 + dx * u;
  const blend = dy <= 4 ? 0 : dy >= 16 ? 1 : (dy - 4) / 12;
  const c1x = flatC1x + (trackedX - flatC1x) * blend;
  const c2x = flatC2x + (trackedX - flatC2x) * blend;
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

interface VerticalBox {
  y: number;
  height: number;
  centerY: number;
}

function computeNonOverlappingVerticalBoxes(
  heights: readonly number[],
  topBound = 32,
  bottomBound = 296,
  minGap = 6,
): VerticalBox[] {
  const n = heights.length;
  if (n === 0) return [];
  if (n === 1) {
    const h = heights[0];
    const y = Math.round((topBound + bottomBound - h) / 2);
    return [{ y, height: h, centerY: y + h / 2 }];
  }
  const totalH = heights.reduce((acc, h) => acc + h, 0);
  const avail = Math.max(totalH + minGap * (n - 1), bottomBound - topBound);
  const gap = Math.max(minGap, (avail - totalH) / (n - 1));
  const out: VerticalBox[] = [];
  let cursorY = topBound;
  for (let i = 0; i < n; i += 1) {
    const h = heights[i];
    const y = Math.round(cursorY);
    out.push({ y, height: h, centerY: y + h / 2 });
    cursorY += h + gap;
  }
  return out;
}

function placeStackedColumnBoxes(
  heights: readonly number[],
  gap: number,
  topBound: number,
  bottomBound: number,
): VerticalBox[] {
  const n = heights.length;
  if (n === 0) return [];
  const totalH = heights.reduce((acc, h) => acc + h, 0) + Math.max(0, n - 1) * gap;
  const avail = Math.max(totalH, bottomBound - topBound);
  let cursorY = topBound + Math.max(0, Math.round((avail - totalH) / 2));
  const out: VerticalBox[] = [];
  for (let i = 0; i < n; i += 1) {
    const h = heights[i];
    const y = Math.round(cursorY);
    out.push({ y, height: h, centerY: y + h / 2 });
    cursorY += h + gap;
  }
  return out;
}

/**
 * Place a column of non-overlapping cards near desired vertical centroids, blending
 * smoothly with evenly spaced stage slots when centroids cluster (e.g., dense full meshes)
 * while guaranteeing zero overlap and zero clipping inside [topBound, bottomBound].
 */
function placeCardsNearTargets(
  heights: readonly number[],
  centroidYs: readonly (number | null)[],
  minGap: number,
  topBound: number,
  bottomBound: number,
): VerticalBox[] {
  const n = heights.length;
  if (n === 0) return [];
  const availH = Math.max(1, bottomBound - topBound);
  if (n === 1) {
    const h = heights[0];
    const desired = centroidYs[0] ?? (topBound + bottomBound) / 2;
    const y = Math.round(Math.max(topBound, Math.min(bottomBound - h, desired - h / 2)));
    return [{ y, height: h, centerY: y + h / 2 }];
  }

  const slotCenters = heights.map((_, idx) => topBound + ((idx + 0.5) / n) * availH);
  const slotStep = availH / n;
  const ys: number[] = heights.map((h, idx) => {
    const c = centroidYs[idx];
    if (c === null || !Number.isFinite(c)) {
      return Math.max(topBound, Math.min(bottomBound - h, slotCenters[idx] - h / 2));
    }
    // Measure how distinct this card's centroid is from every other card's centroid.
    // Cards whose centroids collapse onto the same point (e.g., uniform proxy meshes)
    // spread smoothly toward their balanced vertical slots instead of clumping in the middle,
    // while well-separated cards (e.g., direct rule/node at bottom or localized rules) align directly.
    let nearestDist = Infinity;
    for (let j = 0; j < n; j += 1) {
      if (j === idx) continue;
      const other = centroidYs[j];
      if (other !== null && Number.isFinite(other)) {
        const d = Math.abs(c - other);
        if (d < nearestDist) nearestDist = d;
      }
    }
    const localWeight =
      nearestDist === Infinity
        ? 1
        : Math.max(0, Math.min(1, nearestDist / Math.max(1, slotStep * 0.55)));
    const blendedCenter = localWeight * c + (1 - localWeight) * slotCenters[idx];
    return Math.max(topBound, Math.min(bottomBound - h, blendedCenter - h / 2));
  });

  // Forward pass: enforce minimum vertical separation
  for (let i = 1; i < n; i += 1) {
    const minY = ys[i - 1] + heights[i - 1] + minGap;
    if (ys[i] < minY) ys[i] = minY;
  }

  // Backward pass: clamp bottom and pull predecessors up cleanly
  if (ys[n - 1] + heights[n - 1] > bottomBound) {
    ys[n - 1] = bottomBound - heights[n - 1];
  }
  for (let i = n - 2; i >= 0; i -= 1) {
    const maxY = ys[i + 1] - heights[i] - minGap;
    if (ys[i] > maxY) ys[i] = maxY;
  }

  // Final safety clamp from top
  if (ys[0] < topBound) {
    ys[0] = topBound;
    for (let i = 1; i < n; i += 1) {
      const minY = ys[i - 1] + heights[i - 1] + minGap;
      if (ys[i] < minY) ys[i] = minY;
    }
  }

  return heights.map((h, idx) => {
    const y = Math.round(ys[idx]);
    return { y, height: h, centerY: y + h / 2 };
  });
}

/**
 * Place a column of non-overlapping cards directly at their desired local vertical centroids
 * inside [topBound, bottomBound] without artificial full-height spreading.
 * Ideal inside a self-contained rule band where neighbors are already ordered top-to-bottom.
 */
function placeCardsAtCentroids(
  heights: readonly number[],
  centroidYs: readonly (number | null)[],
  minGap: number,
  topBound: number,
  bottomBound: number,
): VerticalBox[] {
  const n = heights.length;
  if (n === 0) return [];
  const totalH = heights.reduce((acc, h) => acc + h, 0) + Math.max(0, n - 1) * minGap;
  if (n === 1) {
    const h = heights[0];
    const desired = centroidYs[0] ?? (topBound + bottomBound) / 2;
    const y = Math.round(Math.max(topBound, Math.min(bottomBound - h, desired - h / 2)));
    return [{ y, height: h, centerY: y + h / 2 }];
  }
  if (totalH >= bottomBound - topBound - 1) {
    return placeStackedColumnBoxes(heights, minGap, topBound, bottomBound);
  }

  const fallbackStep = (bottomBound - topBound) / n;
  const ys: number[] = heights.map((h, idx) => {
    const c = centroidYs[idx];
    const targetCenter =
      c !== null && Number.isFinite(c) ? c : topBound + (idx + 0.5) * fallbackStep;
    return Math.max(topBound, Math.min(bottomBound - h, targetCenter - h / 2));
  });

  // Forward pass: enforce minimum vertical separation
  for (let i = 1; i < n; i += 1) {
    const minY = ys[i - 1] + heights[i - 1] + minGap;
    if (ys[i] < minY) ys[i] = minY;
  }

  // Backward pass: clamp bottom and pull predecessors up cleanly
  if (ys[n - 1] + heights[n - 1] > bottomBound) {
    ys[n - 1] = bottomBound - heights[n - 1];
  }
  for (let i = n - 2; i >= 0; i -= 1) {
    const maxY = ys[i + 1] - heights[i] - minGap;
    if (ys[i] > maxY) ys[i] = maxY;
  }

  // Final safety clamp from top
  if (ys[0] < topBound) {
    ys[0] = topBound;
    for (let i = 1; i < n; i += 1) {
      const minY = ys[i - 1] + heights[i - 1] + minGap;
      if (ys[i] < minY) ys[i] = minY;
    }
  }

  return heights.map((h, idx) => {
    const y = Math.round(ys[idx]);
    return { y, height: h, centerY: y + h / 2 };
  });
}

interface WireLayoutSpec {
  key: string;
  edgeKey: string;
  fromId: string;
  toId: string;
  corridor: string;
  corridorKind: 'fan-in' | 'fan-out';
  orderHint: number;
  color?: string;
  routeKey?: string;
  kind: StageWire['kind'];
  active: boolean;
  orderIndex?: number;
  flowCount?: number;
  bandRuleId?: string;
}

/**
 * Lay out wires with sorted non-crossing card ports, symmetric parallel lane offsets for
 * routes sharing the same card-to-card edge, and Left-Edge interval-packed horizontal
 * tracks per corridor so vertical runs stay cleanly separated without forming a wall.
 */
function layoutWireSpecs(
  specs: readonly WireLayoutSpec[],
  cardById: ReadonlyMap<string, StageColumnCard>,
): Map<string, StageWire> {
  const result = new Map<string, StageWire>();
  if (specs.length === 0) return result;

  interface WorkingSpec {
    spec: WireLayoutSpec;
    from: StageColumnCard;
    to: StageColumnCard;
    y0: number;
    y3: number;
    laneIndex: number;
    laneCount: number;
    track: number;
    trackFraction: number;
  }

  const working: WorkingSpec[] = [];
  for (const spec of specs) {
    const from = cardById.get(spec.fromId);
    const to = cardById.get(spec.toId);
    if (!from || !to) continue;
    working.push({
      spec,
      from,
      to,
      y0: from.centerY,
      y3: to.centerY,
      laneIndex: 0,
      laneCount: 1,
      track: 0,
      trackFraction: 0.48,
    });
  }
  if (working.length === 0) return result;

  // 1. Allocate sorted non-crossing ports along each card's outgoing (right) & incoming (left) edges
  const outgoingByCard = new Map<string, WorkingSpec[]>();
  const incomingByCard = new Map<string, WorkingSpec[]>();
  for (const item of working) {
    let outList = outgoingByCard.get(item.from.id);
    if (!outList) {
      outList = [];
      outgoingByCard.set(item.from.id, outList);
    }
    outList.push(item);

    let inList = incomingByCard.get(item.to.id);
    if (!inList) {
      inList = [];
      incomingByCard.set(item.to.id, inList);
    }
    inList.push(item);
  }

  for (const list of outgoingByCard.values()) {
    list.sort((a, b) => {
      if (a.to.centerY !== b.to.centerY) return a.to.centerY - b.to.centerY;
      if (a.spec.orderHint !== b.spec.orderHint) return a.spec.orderHint - b.spec.orderHint;
      return a.spec.key.localeCompare(b.spec.key);
    });
    const card = list[0].from;
    const k = list.length;
    if (k === 1) {
      list[0].y0 = card.centerY;
    } else {
      const pad = Math.min(7, Math.max(4, card.height * 0.14));
      const usable = Math.max(0, card.height - 2 * pad);
      const maxStep = k <= 3 ? 8.5 : k <= 5 ? 6.8 : 5.4;
      const step = usable > 0 ? Math.min(maxStep, usable / (k - 1)) : 0;
      for (let i = 0; i < k; i += 1) {
        list[i].y0 = card.centerY + (i - (k - 1) / 2) * step;
      }
    }
  }

  for (const list of incomingByCard.values()) {
    list.sort((a, b) => {
      if (a.from.centerY !== b.from.centerY) return a.from.centerY - b.from.centerY;
      if (a.spec.orderHint !== b.spec.orderHint) return a.spec.orderHint - b.spec.orderHint;
      return a.spec.key.localeCompare(b.spec.key);
    });
    const card = list[0].to;
    const k = list.length;
    if (k === 1) {
      list[0].y3 = card.centerY;
    } else {
      const pad = Math.min(7, Math.max(4, card.height * 0.14));
      const usable = Math.max(0, card.height - 2 * pad);
      const maxStep = k <= 3 ? 8.5 : k <= 5 ? 6.8 : 5.4;
      const step = usable > 0 ? Math.min(maxStep, usable / (k - 1)) : 0;
      for (let i = 0; i < k; i += 1) {
        list[i].y3 = card.centerY + (i - (k - 1) / 2) * step;
      }
    }
  }

  // 2. Annotate parallel lane indices for distinct routes sharing the exact same (from -> to) edge
  const byEdge = new Map<string, WorkingSpec[]>();
  for (const item of working) {
    let list = byEdge.get(item.spec.edgeKey);
    if (!list) {
      list = [];
      byEdge.set(item.spec.edgeKey, list);
    }
    list.push(item);
  }
  for (const list of byEdge.values()) {
    if (list.length <= 1) continue;
    list.sort((a, b) => a.y0 + a.y3 - (b.y0 + b.y3));
    for (let i = 0; i < list.length; i += 1) {
      list[i].laneIndex = i;
      list[i].laneCount = list.length;
    }
  }

  // 3. Allocate horizontal tracks per corridor using Left-Edge interval packing + concentric order
  const byCorridor = new Map<string, WorkingSpec[]>();
  for (const item of working) {
    let list = byCorridor.get(item.spec.corridor);
    if (!list) {
      list = [];
      byCorridor.set(item.spec.corridor, list);
    }
    list.push(item);
  }

  for (const list of byCorridor.values()) {
    const sloped = list.filter((item) => Math.abs(item.y3 - item.y0) > 4);
    if (sloped.length === 0) continue;

    const kind = sloped[0].spec.corridorKind;
    sloped.sort((a, b) => {
      // Concentric parallel lanes on the exact same edge never cross each other:
      // downward (y3 > y0): lower lane takes inner/left track, upper lane takes outer/right track
      // upward (y3 < y0): upper lane takes inner/left track, lower lane takes outer/right track
      if (a.spec.edgeKey === b.spec.edgeKey) {
        const down = a.y3 > a.y0;
        return down ? b.laneIndex - a.laneIndex : a.laneIndex - b.laneIndex;
      }
      const spanA = Math.abs(a.y3 - a.y0);
      const spanB = Math.abs(b.y3 - b.y0);
      if (Math.abs(spanA - spanB) > 1) {
        return kind === 'fan-in' ? spanA - spanB : spanB - spanA;
      }
      return Math.min(a.y0, a.y3) - Math.min(b.y0, b.y3);
    });

    const tracks: Array<Array<[number, number]>> = [];
    const intervals = new Map<WorkingSpec, [number, number]>();

    for (const item of sloped) {
      const iv: [number, number] = [Math.min(item.y0, item.y3) - 0.5, Math.max(item.y0, item.y3) + 0.5];
      intervals.set(item, iv);
      let assigned = -1;
      for (let t = 0; t < tracks.length; t += 1) {
        let overlaps = false;
        for (const existing of tracks[t]) {
          if (iv[0] < existing[1] && existing[0] < iv[1]) {
            overlaps = true;
            break;
          }
        }
        if (!overlaps) {
          assigned = t;
          break;
        }
      }
      if (assigned === -1) {
        assigned = tracks.length;
        tracks.push([]);
      }
      tracks[assigned].push(iv);
      item.track = assigned;
    }

    // Normalize track fractions within each overlapping interval component so local clusters
    // use the corridor cleanly without cramming sparse bands to one side.
    const byTop = [...sloped].sort((a, b) => intervals.get(a)![0] - intervals.get(b)![0]);
    let comp: WorkingSpec[] = [];
    let compMaxY = -Infinity;
    const flushComponent = () => {
      if (comp.length === 0) return;
      let maxTrack = 0;
      for (const item of comp) {
        if (item.track > maxTrack) maxTrack = item.track;
      }
      if (maxTrack === 0) {
        for (const item of comp) item.trackFraction = 0.48;
      } else {
        const lo = maxTrack === 1 ? 0.32 : maxTrack === 2 ? 0.24 : 0.16;
        const hi = maxTrack === 1 ? 0.68 : maxTrack === 2 ? 0.76 : 0.86;
        for (const item of comp) {
          item.trackFraction = lo + (item.track / maxTrack) * (hi - lo);
        }
      }
      comp = [];
    };

    for (const item of byTop) {
      const iv = intervals.get(item)!;
      if (comp.length === 0) {
        comp.push(item);
        compMaxY = iv[1];
      } else if (iv[0] < compMaxY) {
        comp.push(item);
        if (iv[1] > compMaxY) compMaxY = iv[1];
      } else {
        flushComponent();
        comp.push(item);
        compMaxY = iv[1];
      }
    }
    flushComponent();
  }

  // 4. Emit CubicSegment paths
  for (const item of working) {
    const x0 = item.from.x + item.from.width - 1;
    const x3 = item.to.x + 1;
    const built = makeTrackedCubicPath(x0, item.y0, x3, item.y3, item.trackFraction);
    result.set(item.spec.key, {
      id: item.spec.edgeKey,
      d: built.d,
      segment: built.segment,
      kind: item.spec.kind,
      active: item.spec.active,
      orderIndex: item.spec.orderIndex,
      color: item.spec.color,
      routeKey: item.spec.routeKey,
      edgeKey: item.spec.edgeKey,
      laneIndex: item.laneIndex,
      laneCount: item.laneCount,
      flowCount: item.spec.flowCount,
      bandRuleId: item.spec.bandRuleId,
    });
  }

  return result;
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
  const minHeight = 312;

  if (connections.length === 0) {
    return {
      width: Math.max(300, Math.round(options.stageWidth ?? 366)),
      height: minHeight,
      isChainedLayout: false,
      isRuleBanded: false,
      hasStaticExit: false,
      columnCaptions: [],
      apps: [],
      rules: [],
      relays: [],
      nodes: [],
      backgroundWires: [],
      inactiveWires: [],
      activeWires: [],
      activeSegments: [],
      activeStationIds: [],
      activeFlowId: null,
      routeCount: 0,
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
    stationIds: string[];
    routeKey: string;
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
    const stationIds =
      hops.isChained && relayId
        ? [app.groupKey, ruleId, relayId, nodeId]
        : [app.groupKey, ruleId, nodeId];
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
      stationIds,
      routeKey: stationIds.join('|'),
    };
  });

  const isChainedLayout = enriched.some((item) => item.hops.isChained);
  const width = Math.max(300, Math.round(options.stageWidth ?? (isChainedLayout ? 374 : 366)));

  const appMap = new Map<string, AggregatedEntry>();
  const ruleMap = new Map<string, AggregatedEntry>();
  const relayMap = new Map<string, AggregatedEntry>();
  const nodeMap = new Map<string, AggregatedEntry>();

  interface RouteSummary {
    routeKey: string;
    appId: string;
    ruleId: string;
    relayId: string | null;
    nodeId: string;
    stationIds: string[];
    edgeKeys: string[];
    isDirect: boolean;
    isChained: boolean;
    count: number;
    score: number;
  }

  const routeMap = new Map<string, RouteSummary>();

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

    const existingRoute = routeMap.get(item.routeKey);
    if (existingRoute) {
      existingRoute.count += 1;
      existingRoute.score += item.score;
    } else {
      const edgeKeys: string[] = [];
      for (let i = 0; i < item.stationIds.length - 1; i += 1) {
        edgeKeys.push(`${item.stationIds[i]}->${item.stationIds[i + 1]}`);
      }
      routeMap.set(item.routeKey, {
        routeKey: item.routeKey,
        appId: item.app.groupKey,
        ruleId: item.ruleId,
        relayId: item.hops.isChained ? item.relayId : null,
        nodeId: item.nodeId,
        stationIds: item.stationIds,
        edgeKeys,
        isDirect: item.hops.isDirect,
        isChained: item.hops.isChained && Boolean(item.relayId),
        count: 1,
        score: item.score,
      });
    }
  }

  for (const entry of appMap.values()) {
    if (!entry.hasProcessName && entry.hosts && entry.hosts.size === 1) {
      const onlyHost = Array.from(entry.hosts)[0];
      if (onlyHost) entry.label = onlyHost.replace(/^www\./i, '');
    }
  }

  // Only highlight focused route(s) when the user explicitly tapped a stage card;
  // never lock default stage highlight/animation onto a single high-traffic flow.
  let focusedFlow: EnrichedFlow | null = null;
  const focusedRouteKeys = new Set<string>();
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
      for (const item of matched) {
        focusedRouteKeys.add(item.routeKey);
      }
    }
  }

  // Show ALL actual stations (adaptive stage — never drop apps/rules/relays/nodes)
  // Order columns right-to-left using stable topological barycenter + connection count + label
  // (avoiding volatile instantaneous throughput scores so cards never shuffle mid-animation).
  const orderedNodes = Array.from(nodeMap.values()).sort((a, b) => {
    if (Boolean(a.isDirect) !== Boolean(b.isDirect)) return a.isDirect ? 1 : -1;
    if (Boolean(a.isStaticExit) !== Boolean(b.isStaticExit)) return a.isStaticExit ? -1 : 1;
    if (b.count !== a.count) return b.count - a.count;
    return a.label.localeCompare(b.label);
  });
  const nodeRank = new Map(orderedNodes.map((entry, idx) => [entry.id, idx]));

  const relayWeightedSum = new Map<string, { sum: number; weight: number }>();
  for (const route of routeMap.values()) {
    if (!route.relayId) continue;
    const rank = nodeRank.get(route.nodeId) ?? 0;
    const w = route.count;
    const prev = relayWeightedSum.get(route.relayId) ?? { sum: 0, weight: 0 };
    prev.sum += rank * w;
    prev.weight += w;
    relayWeightedSum.set(route.relayId, prev);
  }
  const orderedRelays = isChainedLayout
    ? Array.from(relayMap.values()).sort((a, b) => {
        const ra = relayWeightedSum.get(a.id);
        const rb = relayWeightedSum.get(b.id);
        const baryA = ra && ra.weight > 0 ? ra.sum / ra.weight : 0;
        const baryB = rb && rb.weight > 0 ? rb.sum / rb.weight : 0;
        if (Math.abs(baryA - baryB) > 0.01) return baryA - baryB;
        if (b.count !== a.count) return b.count - a.count;
        return a.label.localeCompare(b.label);
      })
    : [];
  const relayRank = new Map(orderedRelays.map((entry, idx) => [entry.id, idx]));

  const ruleWeightedSum = new Map<string, { sum: number; weight: number; chainedWeight: number }>();
  for (const route of routeMap.values()) {
    const nRank = nodeRank.get(route.nodeId) ?? 0;
    const targetRank =
      route.isChained && route.relayId !== null
        ? (relayRank.get(route.relayId) ?? nRank) * 0.6 + nRank * 0.4
        : nRank;
    const w = route.count;
    const prev = ruleWeightedSum.get(route.ruleId) ?? { sum: 0, weight: 0, chainedWeight: 0 };
    prev.sum += targetRank * w;
    prev.weight += w;
    if (route.isChained) prev.chainedWeight += w;
    ruleWeightedSum.set(route.ruleId, prev);
  }
  const orderedRules = Array.from(ruleMap.values()).sort((a, b) => {
    const ra = ruleWeightedSum.get(a.id);
    const rb = ruleWeightedSum.get(b.id);
    const baryA = ra && ra.weight > 0 ? ra.sum / ra.weight : 0;
    const baryB = rb && rb.weight > 0 ? rb.sum / rb.weight : 0;
    if (Math.abs(baryA - baryB) > 0.01) return baryA - baryB;
    if (b.count !== a.count) return b.count - a.count;
    return a.label.localeCompare(b.label);
  });
  const ruleRank = new Map(orderedRules.map((entry, idx) => [entry.id, idx]));

  const appRuleBary = new Map<string, { ruleSum: number; nodeSum: number; weight: number }>();
  for (const route of routeMap.values()) {
    const rRank = ruleRank.get(route.ruleId) ?? 0;
    const nRank = nodeRank.get(route.nodeId) ?? 0;
    const w = route.count;
    const prev = appRuleBary.get(route.appId) ?? { ruleSum: 0, nodeSum: 0, weight: 0 };
    prev.ruleSum += rRank * w;
    prev.nodeSum += nRank * w;
    prev.weight += w;
    appRuleBary.set(route.appId, prev);
  }
  const orderedApps = Array.from(appMap.values()).sort((a, b) => {
    const ba = appRuleBary.get(a.id);
    const bb = appRuleBary.get(b.id);
    const ruleA = ba && ba.weight > 0 ? ba.ruleSum / ba.weight : 0;
    const ruleB = bb && bb.weight > 0 ? bb.ruleSum / bb.weight : 0;
    if (Math.abs(ruleA - ruleB) > 0.01) return ruleA - ruleB;
    const nodeA = ba && ba.weight > 0 ? ba.nodeSum / ba.weight : 0;
    const nodeB = bb && bb.weight > 0 ? bb.nodeSum / bb.weight : 0;
    if (Math.abs(nodeA - nodeB) > 0.01) return nodeA - nodeB;
    if (b.count !== a.count) return b.count - a.count;
    return a.label.localeCompare(b.label);
  });

  const hasStaticExit = orderedNodes.some((entry) => Boolean(entry.isStaticExit));
  const hasDirectCnStatic =
    !isChainedLayout &&
    orderedNodes.some((entry) => entry.isStaticExit && entry.staticExitMode === 'direct-cn');

  const baseW = isChainedLayout ? 374 : 366;
  const scale = width / baseW;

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
    appW = Math.round(117 * scale);
    ruleW = Math.round(64 * scale);
    nodeW = Math.round((hasStaticExit ? 112 : 100) * scale);
    nodeX = width - 4 - nodeW;
    // Center the rule column evenly between app right edge and node left edge for generous wire corridors
    const corridorSpan = nodeX - (appX + appW) - ruleW;
    ruleX = Math.round(appX + appW + corridorSpan / 2);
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

  // Adaptive vertical sizing: small topologies keep the familiar 312px stage;
  // larger topologies expand cleanly with full card height, zero squishing, and zero overlap.
  const isCompactStage =
    orderedApps.length <= 4 &&
    orderedRules.length <= 3 &&
    orderedRelays.length <= 3 &&
    orderedNodes.length <= 4;

  const appCardH = 34;
  const relayCardH = orderedRelays.length <= 2 ? 68 : orderedRelays.length === 3 ? 62 : 56;

  // Count distinct connected apps/nodes per rule to give busy rules gentle extra port breathing room on tall stages
  const ruleAppSet = new Map<string, Set<string>>();
  const ruleOutSet = new Map<string, Set<string>>();
  for (const route of routeMap.values()) {
    let aSet = ruleAppSet.get(route.ruleId);
    if (!aSet) {
      aSet = new Set();
      ruleAppSet.set(route.ruleId, aSet);
    }
    aSet.add(route.appId);
    let oSet = ruleOutSet.get(route.ruleId);
    if (!oSet) {
      oSet = new Set();
      ruleOutSet.set(route.ruleId, oSet);
    }
    oSet.add(route.relayId ?? route.nodeId);
  }

  const ruleHeights = orderedRules.map((entry) => {
    if (isCompactStage) return 62;
    const deg = Math.max(ruleAppSet.get(entry.id)?.size ?? 0, ruleOutSet.get(entry.id)?.size ?? 0);
    return Math.min(82, Math.max(62, 54 + Math.min(9, deg) * 3));
  });
  const appHeights = orderedApps.map(() => appCardH);
  const relayHeights = orderedRelays.map(() => relayCardH);
  const nodeHeights = orderedNodes.map((entry) => {
    if (isChainedLayout) {
      if (orderedNodes.length <= 2) return entry.isDirect ? 76 : 84;
      if (orderedNodes.length === 3) return 72;
      return entry.isStaticExit ? Math.max(66, relayCardH + 6) : 62;
    }
    if (entry.isStaticExit) {
      return orderedNodes.length <= 3 ? 78 : 68;
    }
    return 54;
  });

  const appGap = orderedApps.length <= 4 ? 16 : orderedApps.length <= 8 ? 10 : 8;
  const ruleGap = orderedRules.length <= 3 ? 18 : orderedRules.length <= 6 ? 12 : 10;
  const relayGap = orderedRelays.length <= 3 ? 16 : 10;
  const nodeGap = orderedNodes.length <= 4 ? 14 : 10;

  const colReqHeight = (hs: readonly number[], gap: number): number =>
    hs.length === 0 ? 0 : hs.reduce((acc, h) => acc + h, 0) + Math.max(0, hs.length - 1) * gap;

  const appColH = colReqHeight(appHeights, appGap);
  const ruleColH = colReqHeight(ruleHeights, ruleGap);
  const relayColH = colReqHeight(relayHeights, relayGap);
  const nodeColH = colReqHeight(nodeHeights, nodeGap);

  const topBound = 32;
  const bottomPad = 16;

  // Determine whether to lay out as per-rule local bands so rules & destination nodes stay
  // right beside their connected apps (preventing multi-screen vertical wire bundles when
  // 20-100 apps span multiple rules and nodes). Small / 1-screen topologies and few-app
  // fan-out graphs (e.g. 4 apps -> 6 rules) stay in unified mode.
  const distinctAppRulePairs = new Set<string>();
  const distinctRuleOutPairs = new Set<string>();
  for (const route of routeMap.values()) {
    distinctAppRulePairs.add(`${route.appId}|${route.ruleId}`);
    distinctRuleOutPairs.add(`${route.ruleId}|${route.relayId ?? route.nodeId}`);
  }
  const avgRulesPerApp = appMap.size > 0 ? distinctAppRulePairs.size / appMap.size : 1;
  const isRuleBanded =
    !isCompactStage &&
    orderedRules.length >= 2 &&
    avgRulesPerApp <= 2.0 &&
    (appColH > 600 || (orderedRules.length >= 4 && distinctRuleOutPairs.size >= 12));

  const corridorFor = (
    from: StageColumnCard,
    to: StageColumnCard,
    bandPrefix?: string,
  ): { corridor: string; corridorKind: 'fan-in' | 'fan-out' } => {
    const base =
      from.column === 'app'
        ? 'app->rule'
        : from.column === 'rule' && to.column === 'relay'
          ? 'rule->relay'
          : from.column === 'relay' && to.column === 'node'
            ? 'relay->node'
            : 'rule->node';
    return {
      corridor: bandPrefix ? `${bandPrefix}:${base}` : base,
      corridorKind: from.column === 'app' ? 'fan-in' : 'fan-out',
    };
  };

  const activeKindFor = (from: StageColumnCard, to: StageColumnCard): StageWire['kind'] =>
    from.column === 'app' ? 'active-app' : to.column === 'relay' ? 'active-relay' : 'active-node';

  const baseKindFor = (from: StageColumnCard, to: StageColumnCard): StageWire['kind'] => {
    if (from.column === 'app') return 'inactive-muted';
    if (to.isDirect) return 'inactive-muted';
    return 'inactive-strong';
  };

  if (isRuleBanded) {
    // Rule-Banded Adaptive Stage:
    // Each rule forms a self-contained horizontal band with its own connected apps on the left,
    // the rule card centered in the middle, and its destination (relays &) nodes directly across
    // on the right, ordered identically top-to-bottom so wires stay short, local, and non-crossing.
    const bandRules = Array.from(ruleMap.values()).sort((a, b) => {
      const aDirect = a.id === 'rule:直连';
      const bDirect = b.id === 'rule:直连';
      if (aDirect !== bDirect) return aDirect ? 1 : -1;
      if (b.count !== a.count) return b.count - a.count;
      return a.label.localeCompare(b.label);
    });

    const appBandSets = new Map<string, Set<string>>();
    const relayBandSets = new Map<string, Set<string>>();
    const nodeBandSets = new Map<string, Set<string>>();
    for (const item of enriched) {
      let aBands = appBandSets.get(item.app.groupKey);
      if (!aBands) {
        aBands = new Set();
        appBandSets.set(item.app.groupKey, aBands);
      }
      aBands.add(item.ruleId);

      if (item.hops.isChained && item.relayId) {
        let rBands = relayBandSets.get(item.relayId);
        if (!rBands) {
          rBands = new Set();
          relayBandSets.set(item.relayId, rBands);
        }
        rBands.add(item.ruleId);
      }

      let nBands = nodeBandSets.get(item.nodeId);
      if (!nBands) {
        nBands = new Set();
        nodeBandSets.set(item.nodeId, nBands);
      }
      nBands.add(item.ruleId);
    }

    const scopedCardId = (canonicalId: string, ruleId: string, usageMap: Map<string, Set<string>>): string =>
      (usageMap.get(canonicalId)?.size ?? 0) > 1 ? `${canonicalId}@@${ruleId}` : canonicalId;

    interface BandEnrichedFlow {
      item: EnrichedFlow;
      appCardId: string;
      ruleCardId: string;
      relayCardId: string | null;
      nodeCardId: string;
      stationIds: string[];
      edgeKeys: string[];
      routeKey: string;
    }

    const bandFlows: BandEnrichedFlow[] = enriched.map((item) => {
      const appCardId = scopedCardId(item.app.groupKey, item.ruleId, appBandSets);
      const ruleCardId = item.ruleId;
      const relayCardId =
        item.hops.isChained && item.relayId
          ? scopedCardId(item.relayId, item.ruleId, relayBandSets)
          : null;
      const nodeCardId = scopedCardId(item.nodeId, item.ruleId, nodeBandSets);
      const stationIds = relayCardId
        ? [appCardId, ruleCardId, relayCardId, nodeCardId]
        : [appCardId, ruleCardId, nodeCardId];
      const edgeKeys: string[] = [];
      for (let i = 0; i < stationIds.length - 1; i += 1) {
        edgeKeys.push(`${stationIds[i]}->${stationIds[i + 1]}`);
      }
      return {
        item,
        appCardId,
        ruleCardId,
        relayCardId,
        nodeCardId,
        stationIds,
        edgeKeys,
        routeKey: stationIds.join('|'),
      };
    });

    // Resolve card tap focus against band-scoped or canonical card IDs
    let focusedBandFlow: BandEnrichedFlow | null = null;
    const focusedBandRouteKeys = new Set<string>();
    const focusedBandStations = new Set<string>();
    if (focus) {
      const matched = bandFlows.filter((bf) => {
        if (focus.column === 'app') return bf.appCardId === focus.id || bf.item.app.groupKey === focus.id;
        if (focus.column === 'rule') return bf.ruleCardId === focus.id;
        if (focus.column === 'relay') return bf.relayCardId === focus.id || bf.item.relayId === focus.id;
        return bf.nodeCardId === focus.id || bf.item.nodeId === focus.id;
      });
      if (matched.length > 0) {
        matched.sort((a, b) => {
          if (a.item.hops.isDirect !== b.item.hops.isDirect) return a.item.hops.isDirect ? 1 : -1;
          if (isChainedLayout && a.item.hops.isChained !== b.item.hops.isChained) {
            return a.item.hops.isChained ? -1 : 1;
          }
          if (b.item.score !== a.item.score) return b.item.score - a.item.score;
          return b.item.conn.durationSec - a.item.conn.durationSec;
        });
        focusedBandFlow = matched[0];
        for (const sid of focusedBandFlow.stationIds) focusedBandStations.add(sid);
        for (const bf of matched) {
          focusedBandRouteKeys.add(bf.routeKey);
        }
      }
    }

    const apps: StageColumnCard[] = [];
    const rules: StageColumnCard[] = [];
    const relays: StageColumnCard[] = [];
    const nodes: StageColumnCard[] = [];

    interface BandRouteSummary {
      routeKey: string;
      bandRuleId: string;
      appCardId: string;
      ruleCardId: string;
      relayCardId: string | null;
      nodeCardId: string;
      stationIds: string[];
      edgeKeys: string[];
      isDirect: boolean;
      isChained: boolean;
      count: number;
      score: number;
    }

    interface BandBuildInfo {
      bandIdx: number;
      ruleId: string;
      routes: BandRouteSummary[];
      nodeCount: number;
      relayCount: number;
    }

    const bandRouteMapAll = new Map<string, BandRouteSummary>();
    const bandInfos: BandBuildInfo[] = [];

    const flowsByRule = new Map<string, BandEnrichedFlow[]>();
    for (const bf of bandFlows) {
      let list = flowsByRule.get(bf.ruleCardId);
      if (!list) {
        list = [];
        flowsByRule.set(bf.ruleCardId, list);
      }
      list.push(bf);
    }

    const bandGap = 24;
    let cursorY = topBound;

    for (let bIdx = 0; bIdx < bandRules.length; bIdx += 1) {
      const ruleEntry = bandRules[bIdx];
      const ruleId = ruleEntry.id;
      const bFlows = flowsByRule.get(ruleId) ?? [];
      if (bFlows.length === 0) continue;

      const bAppMap = new Map<string, AggregatedEntry & { canonicalId: string }>();
      const bRelayMap = new Map<string, AggregatedEntry & { canonicalId: string }>();
      const bNodeMap = new Map<string, AggregatedEntry & { canonicalId: string }>();
      const bRouteMap = new Map<string, BandRouteSummary>();

      for (const bf of bFlows) {
        const { item } = bf;
        const cleanHost = item.conn.host.trim();
        const existingApp = bAppMap.get(bf.appCardId);
        if (existingApp) {
          existingApp.count += 1;
          existingApp.score += item.score;
          if (!existingApp.iconId && item.app.stageIconId) existingApp.iconId = item.app.stageIconId;
          if (cleanHost && existingApp.hosts) existingApp.hosts.add(cleanHost);
        } else {
          const globalApp = appMap.get(item.app.groupKey);
          bAppMap.set(bf.appCardId, {
            id: bf.appCardId,
            canonicalId: item.app.groupKey,
            label: globalApp?.label ?? item.app.stageLabel,
            count: 1,
            score: item.score,
            iconId: globalApp?.iconId ?? item.app.stageIconId,
            hasProcessName: Boolean(item.app.processLabel),
            hosts: cleanHost ? new Set([cleanHost]) : new Set(),
          });
        }

        if (bf.relayCardId && item.relayId && item.relayLabel && item.hops.relayNode) {
          const existingRelay = bRelayMap.get(bf.relayCardId);
          if (existingRelay) {
            existingRelay.count += 1;
            existingRelay.score += item.score;
          } else {
            bRelayMap.set(bf.relayCardId, {
              id: bf.relayCardId,
              canonicalId: item.relayId,
              label: item.relayLabel,
              count: 1,
              score: item.score,
              rawNodeName: item.hops.relayNode,
              isDirect: false,
            });
          }
        }

        const existingNode = bNodeMap.get(bf.nodeCardId);
        if (existingNode) {
          existingNode.count += 1;
          existingNode.score += item.score;
          if (item.isStaticExit) {
            existingNode.isStaticExit = true;
            existingNode.label = '静态出口';
            if (item.staticExitMode === 'direct-cn' || !existingNode.staticExitMode) {
              existingNode.staticExitMode = item.staticExitMode;
            }
          }
        } else {
          bNodeMap.set(bf.nodeCardId, {
            id: bf.nodeCardId,
            canonicalId: item.nodeId,
            label: item.nodeLabel,
            count: 1,
            score: item.score,
            rawNodeName: item.hops.exitNode,
            isDirect: item.hops.isDirect,
            isStaticExit: item.isStaticExit,
            staticExitMode: item.staticExitMode,
          });
        }

        const existingRoute = bRouteMap.get(bf.routeKey);
        if (existingRoute) {
          existingRoute.count += 1;
          existingRoute.score += item.score;
        } else {
          const summary: BandRouteSummary = {
            routeKey: bf.routeKey,
            bandRuleId: ruleId,
            appCardId: bf.appCardId,
            ruleCardId: ruleId,
            relayCardId: bf.relayCardId,
            nodeCardId: bf.nodeCardId,
            stationIds: bf.stationIds,
            edgeKeys: bf.edgeKeys,
            isDirect: item.hops.isDirect,
            isChained: Boolean(bf.relayCardId),
            count: 1,
            score: item.score,
          };
          bRouteMap.set(bf.routeKey, summary);
          bandRouteMapAll.set(bf.routeKey, summary);
        }
      }

      const bNodes = Array.from(bNodeMap.values()).sort((a, b) => {
        if (Boolean(a.isDirect) !== Boolean(b.isDirect)) return a.isDirect ? 1 : -1;
        if (Boolean(a.isStaticExit) !== Boolean(b.isStaticExit)) return a.isStaticExit ? -1 : 1;
        if (b.count !== a.count) return b.count - a.count;
        return a.label.localeCompare(b.label);
      });
      const bNodeRank = new Map(bNodes.map((e, i) => [e.id, i]));

      const bRelayAccum = new Map<string, { sum: number; weight: number }>();
      for (const r of bRouteMap.values()) {
        if (!r.relayCardId) continue;
        const nRank = bNodeRank.get(r.nodeCardId) ?? 0;
        const prev = bRelayAccum.get(r.relayCardId) ?? { sum: 0, weight: 0 };
        prev.sum += nRank * r.count;
        prev.weight += r.count;
        bRelayAccum.set(r.relayCardId, prev);
      }
      const bRelays = isChainedLayout
        ? Array.from(bRelayMap.values()).sort((a, b) => {
            const ra = bRelayAccum.get(a.id);
            const rb = bRelayAccum.get(b.id);
            const ba = ra && ra.weight > 0 ? ra.sum / ra.weight : 0;
            const bb = rb && rb.weight > 0 ? rb.sum / rb.weight : 0;
            if (Math.abs(ba - bb) > 0.01) return ba - bb;
            if (b.count !== a.count) return b.count - a.count;
            return a.label.localeCompare(b.label);
          })
        : [];
      const bRelayRank = new Map(bRelays.map((e, i) => [e.id, i]));

      // Order band apps in exact destination-node rank order so App->Rule and Rule->Node are 100% parallel & non-crossing
      const bAppAccum = new Map<string, { nodeSum: number; relaySum: number; weight: number }>();
      for (const r of bRouteMap.values()) {
        const nRank = bNodeRank.get(r.nodeCardId) ?? 0;
        const rRank = r.relayCardId ? (bRelayRank.get(r.relayCardId) ?? nRank) : nRank;
        const prev = bAppAccum.get(r.appCardId) ?? { nodeSum: 0, relaySum: 0, weight: 0 };
        prev.nodeSum += nRank * r.count;
        prev.relaySum += rRank * r.count;
        prev.weight += r.count;
        bAppAccum.set(r.appCardId, prev);
      }
      const bApps = Array.from(bAppMap.values()).sort((a, b) => {
        const ba = bAppAccum.get(a.id);
        const bb = bAppAccum.get(b.id);
        const nA = ba && ba.weight > 0 ? ba.nodeSum / ba.weight : 0;
        const nB = bb && bb.weight > 0 ? bb.nodeSum / bb.weight : 0;
        if (Math.abs(nA - nB) > 0.01) return nA - nB;
        const rA = ba && ba.weight > 0 ? ba.relaySum / ba.weight : 0;
        const rB = bb && bb.weight > 0 ? bb.relaySum / bb.weight : 0;
        if (Math.abs(rA - rB) > 0.01) return rA - rB;
        if (b.count !== a.count) return b.count - a.count;
        return a.label.localeCompare(b.label);
      });

      const bAppHeights = bApps.map(() => appCardH);
      const bRelayHeights = bRelays.map(() => (bRelays.length <= 2 ? 68 : bRelays.length === 3 ? 62 : 56));
      const bNodeHeights = bNodes.map((entry) => {
        if (isChainedLayout) {
          if (bNodes.length <= 2) return entry.isDirect ? 76 : 84;
          if (bNodes.length === 3) return 72;
          return entry.isStaticExit ? 66 : 62;
        }
        if (entry.isStaticExit) return bNodes.length <= 3 ? 78 : 68;
        return 54;
      });
      const bDeg = Math.max(
        bApps.length,
        bRelays.length,
        bNodes.length,
        bRouteMap.size <= STAGE_ROUTE_PALETTE.length ? bRouteMap.size : 0,
      );
      const bRuleH = Math.min(92, Math.max(62, Math.round(52 + Math.min(11, bDeg) * 3.6)));

      const bAppGap = 6;
      const bRelayGap = 8;
      const bNodeGap = 6;
      const bAppMinH = colReqHeight(bAppHeights, bAppGap);
      const bRelayMinH = colReqHeight(bRelayHeights, bRelayGap);
      const bNodeMinH = colReqHeight(bNodeHeights, bNodeGap);
      const bandH = Math.max(bAppMinH, bRuleH, bRelayMinH, bNodeMinH);
      const bandTop = cursorY;
      const bandBottom = bandTop + bandH;

      const computeBandCentroids = (
        ids: readonly string[],
        neighborCenterById: ReadonlyMap<string, number>,
        getPair: (r: BandRouteSummary) => { selfId: string | null; otherId: string | null },
      ): Array<number | null> => {
        const acc = new Map<string, { sum: number; weight: number }>();
        for (const r of bRouteMap.values()) {
          const { selfId, otherId } = getPair(r);
          if (!selfId || !otherId) continue;
          const otherY = neighborCenterById.get(otherId);
          if (otherY === undefined) continue;
          const prev = acc.get(selfId) ?? { sum: 0, weight: 0 };
          prev.sum += otherY * r.count;
          prev.weight += r.count;
          acc.set(selfId, prev);
        }
        return ids.map((id) => {
          const entry = acc.get(id);
          return entry && entry.weight > 0 ? entry.sum / entry.weight : null;
        });
      };

      const bRuleY = Math.round(bandTop + (bandH - bRuleH) / 2);
      const bRuleBox: VerticalBox = { y: bRuleY, height: bRuleH, centerY: bRuleY + bRuleH / 2 };

      let bAppBoxes: VerticalBox[];
      let bRelayBoxes: VerticalBox[];
      let bNodeBoxes: VerticalBox[];

      if (bNodeMinH >= bAppMinH && bNodeMinH >= bRelayMinH) {
        bNodeBoxes = placeStackedColumnBoxes(bNodeHeights, bNodeGap, bandTop, bandBottom);
        const nodeCenterMap = new Map(bNodes.map((e, i) => [e.id, bNodeBoxes[i].centerY]));
        const relayCentroids = computeBandCentroids(
          bRelays.map((e) => e.id),
          nodeCenterMap,
          (r) => ({ selfId: r.relayCardId, otherId: r.nodeCardId }),
        );
        bRelayBoxes = placeCardsAtCentroids(bRelayHeights, relayCentroids, bRelayGap, bandTop, bandBottom);
        const appTargetCentroids = computeBandCentroids(
          bApps.map((e) => e.id),
          nodeCenterMap,
          (r) => ({ selfId: r.appCardId, otherId: r.nodeCardId }),
        );
        bAppBoxes = placeCardsAtCentroids(bAppHeights, appTargetCentroids, bAppGap, bandTop, bandBottom);
      } else if (bAppMinH >= bRelayMinH) {
        bAppBoxes = placeStackedColumnBoxes(bAppHeights, bAppGap, bandTop, bandBottom);
        const appCenterMap = new Map(bApps.map((e, i) => [e.id, bAppBoxes[i].centerY]));
        const nodeCentroids = computeBandCentroids(
          bNodes.map((e) => e.id),
          appCenterMap,
          (r) => ({ selfId: r.nodeCardId, otherId: r.appCardId }),
        );
        bNodeBoxes = placeCardsAtCentroids(bNodeHeights, nodeCentroids, bNodeGap, bandTop, bandBottom);
        const nodeCenterMap = new Map(bNodes.map((e, i) => [e.id, bNodeBoxes[i].centerY]));
        const relayCentroids = computeBandCentroids(
          bRelays.map((e) => e.id),
          nodeCenterMap,
          (r) => ({ selfId: r.relayCardId, otherId: r.nodeCardId }),
        );
        bRelayBoxes = placeCardsAtCentroids(bRelayHeights, relayCentroids, bRelayGap, bandTop, bandBottom);
      } else {
        bRelayBoxes = placeStackedColumnBoxes(bRelayHeights, bRelayGap, bandTop, bandBottom);
        const relayCenterMap = new Map(bRelays.map((e, i) => [e.id, bRelayBoxes[i].centerY]));
        const nodeCentroids = computeBandCentroids(
          bNodes.map((e) => e.id),
          relayCenterMap,
          (r) => ({ selfId: r.nodeCardId, otherId: r.relayCardId }),
        );
        bNodeBoxes = placeCardsAtCentroids(bNodeHeights, nodeCentroids, bNodeGap, bandTop, bandBottom);
        const nodeCenterMap = new Map(bNodes.map((e, i) => [e.id, bNodeBoxes[i].centerY]));
        const appCentroids = computeBandCentroids(
          bApps.map((e) => e.id),
          nodeCenterMap,
          (r) => ({ selfId: r.appCardId, otherId: r.nodeCardId }),
        );
        bAppBoxes = placeCardsAtCentroids(bAppHeights, appCentroids, bAppGap, bandTop, bandBottom);
      }

      for (let i = 0; i < bApps.length; i += 1) {
        const entry = bApps[i];
        const box = bAppBoxes[i];
        apps.push({
          id: entry.id,
          canonicalId: entry.canonicalId,
          bandRuleId: ruleId,
          column: 'app',
          label: entry.label,
          count: entry.count,
          iconId: entry.iconId ?? null,
          x: appX,
          y: box.y,
          width: appW,
          height: box.height,
          centerY: box.centerY,
          active: focusedBandStations.has(entry.id),
        });
      }

      rules.push({
        id: ruleId,
        canonicalId: ruleId,
        bandRuleId: ruleId,
        column: 'rule',
        label: ruleEntry.label,
        count: ruleEntry.count,
        x: ruleX,
        y: bRuleBox.y,
        width: ruleW,
        height: bRuleBox.height,
        centerY: bRuleBox.centerY,
        active: focusedBandStations.has(ruleId),
      });

      for (let i = 0; i < bRelays.length; i += 1) {
        const entry = bRelays[i];
        const box = bRelayBoxes[i];
        relays.push({
          id: entry.id,
          canonicalId: entry.canonicalId,
          bandRuleId: ruleId,
          column: 'relay',
          label: entry.label,
          count: entry.count,
          rawNodeName: entry.rawNodeName,
          isDirect: false,
          x: relayX,
          y: box.y,
          width: relayW,
          height: box.height,
          centerY: box.centerY,
          active: focusedBandStations.has(entry.id),
        });
      }

      for (let i = 0; i < bNodes.length; i += 1) {
        const entry = bNodes[i];
        const box = bNodeBoxes[i];
        const isChainedDirectCard = Boolean(isChainedLayout && entry.isDirect);
        let secondaryLabel: string | undefined;
        if (!isChainedLayout && entry.isStaticExit) {
          secondaryLabel = entry.staticExitMode === 'direct-cn' ? '直接落地' : '直接转发';
        }
        const countLabel =
          entry.isDirect && hasDirectCnStatic
            ? `国内 ${entry.count} 个连接`
            : `${entry.count} 个连接`;
        nodes.push({
          id: entry.id,
          canonicalId: entry.canonicalId,
          bandRuleId: ruleId,
          column: 'node',
          label: entry.label,
          secondaryLabel,
          countLabel,
          count: entry.count,
          rawNodeName: entry.rawNodeName,
          isDirect: Boolean(entry.isDirect),
          isStaticExit: Boolean(entry.isStaticExit),
          isChainedDirectCard,
          x: nodeX,
          y: box.y,
          width: nodeW,
          height: box.height,
          centerY: box.centerY,
          active: focusedBandStations.has(entry.id),
        });
      }

      bandInfos.push({
        bandIdx: bIdx,
        ruleId,
        routes: Array.from(bRouteMap.values()),
        nodeCount: bNodes.length,
        relayCount: bRelays.length,
      });

      cursorY = bandBottom + bandGap;
    }

    const height = Math.max(minHeight, cursorY - bandGap + bottomPad);

    const cardById = new Map<string, StageColumnCard>();
    for (const c of apps) cardById.set(c.id, c);
    for (const c of rules) cardById.set(c.id, c);
    for (const c of relays) cardById.set(c.id, c);
    for (const c of nodes) cardById.set(c.id, c);

    // Assign per-band end-to-end traceable colors & lay out band-local non-crossing wires
    const routeColorByKey = new Map<string, string>();
    const staticSpecMap = new Map<string, WireLayoutSpec>();
    const staticKeyPerRouteSeg = new Map<string, string[]>();
    const allSortedRoutes: BandRouteSummary[] = [];

    for (const info of bandInfos) {
      const bRoutes = [...info.routes].sort((a, b) => {
        const ay = cardById.get(a.appCardId)?.centerY ?? 0;
        const by = cardById.get(b.appCardId)?.centerY ?? 0;
        if (ay !== by) return ay - by;
        const ny = cardById.get(a.nodeCardId)?.centerY ?? 0;
        const bny = cardById.get(b.nodeCardId)?.centerY ?? 0;
        if (ny !== bny) return ny - bny;
        return a.routeKey.localeCompare(b.routeKey);
      });
      for (const r of bRoutes) allSortedRoutes.push(r);

      const isBandSparse = bRoutes.length <= STAGE_ROUTE_PALETTE.length;
      const bandPrefix = `band:${info.bandIdx}`;
      const bandBranchKeyByRoute = new Map<string, string>();

      if (isBandSparse) {
        for (let i = 0; i < bRoutes.length; i += 1) {
          const r = bRoutes[i];
          routeColorByKey.set(r.routeKey, STAGE_ROUTE_PALETTE[i % STAGE_ROUTE_PALETTE.length]);
          bandBranchKeyByRoute.set(r.routeKey, r.routeKey);
        }
      } else {
        const useDest = info.nodeCount >= 2 || (isChainedLayout && info.relayCount + info.nodeCount >= 2);
        const branchWithY: Array<{ branchKey: string; y: number }> = [];
        const seen = new Set<string>();
        for (const r of bRoutes) {
          const bk = useDest
            ? r.relayCardId
              ? `${r.relayCardId}|${r.nodeCardId}`
              : r.nodeCardId
            : r.appCardId;
          bandBranchKeyByRoute.set(r.routeKey, bk);
          if (!seen.has(bk)) {
            seen.add(bk);
            const anchorId = useDest ? r.nodeCardId : r.appCardId;
            branchWithY.push({ branchKey: bk, y: cardById.get(anchorId)?.centerY ?? 0 });
          }
        }
        branchWithY.sort((a, b) => (a.y !== b.y ? a.y - b.y : a.branchKey.localeCompare(b.branchKey)));
        const bColor = new Map<string, string>();
        for (let i = 0; i < branchWithY.length; i += 1) {
          bColor.set(branchWithY[i].branchKey, STAGE_ROUTE_PALETTE[i % STAGE_ROUTE_PALETTE.length]);
        }
        for (const r of bRoutes) {
          const bk = bandBranchKeyByRoute.get(r.routeKey) ?? r.routeKey;
          routeColorByKey.set(r.routeKey, bColor.get(bk) ?? STAGE_ROUTE_PALETTE[0]);
        }
      }

      for (let rIdx = 0; rIdx < bRoutes.length; rIdx += 1) {
        const route = bRoutes[rIdx];
        const color = routeColorByKey.get(route.routeKey) ?? STAGE_ROUTE_PALETTE[0];
        const branchKey = bandBranchKeyByRoute.get(route.routeKey) ?? route.routeKey;
        const segKeys: string[] = [];

        for (let i = 0; i < route.stationIds.length - 1; i += 1) {
          const fromId = route.stationIds[i];
          const toId = route.stationIds[i + 1];
          const edgeKey = `${fromId}->${toId}`;
          const fromCard = cardById.get(fromId);
          const toCard = cardById.get(toId);
          if (!fromCard || !toCard) continue;
          const specKey = isBandSparse ? `${route.routeKey}::${edgeKey}` : `${branchKey}::${edgeKey}`;
          segKeys.push(specKey);

          const existing = staticSpecMap.get(specKey);
          if (existing) {
            existing.flowCount = (existing.flowCount ?? 0) + route.count;
            continue;
          }
          const { corridor, corridorKind } = corridorFor(fromCard, toCard, bandPrefix);
          const toAnchorY = cardById.get(route.nodeCardId)?.centerY ?? toCard.centerY;
          staticSpecMap.set(specKey, {
            key: specKey,
            edgeKey,
            fromId,
            toId,
            corridor,
            corridorKind,
            orderHint: isBandSparse ? rIdx : toAnchorY * 1000 + rIdx,
            color,
            routeKey: isBandSparse ? route.routeKey : branchKey,
            kind: baseKindFor(fromCard, toCard),
            active: false,
            orderIndex: i,
            flowCount: route.count,
            bandRuleId: info.ruleId,
          });
        }
        staticKeyPerRouteSeg.set(route.routeKey, segKeys);
      }
    }

    const staticWireMap = layoutWireSpecs(Array.from(staticSpecMap.values()), cardById);
    const inactiveWires: StageWire[] = [];
    for (const [specKey, wire] of staticWireMap.entries()) {
      inactiveWires.push({
        ...wire,
        id: specKey,
        edgeKey: wire.edgeKey ?? wire.id,
        active: false,
      });
    }

    // In rule-banded mode every band is clean & non-crossing, so background wires reuse the exact
    // colored per-band geometry (receding softly behind active dogs without ever vanishing into grey).
    const backgroundWires: StageWire[] = inactiveWires.map((w) => ({ ...w }));

    // Focused wires when user explicitly tapped a stage card
    const activeWires: StageWire[] = [];
    const focusedWireMapByRoute = new Map<string, StageWire[]>();
    if (focusedBandRouteKeys.size > 0) {
      const focusedRoutes = allSortedRoutes.filter((r) => focusedBandRouteKeys.has(r.routeKey));
      const focusedSpecs: WireLayoutSpec[] = [];
      const usedFocusColors = new Set<string>();
      const focusRouteColors = new Map<string, string>();
      for (const r of focusedRoutes) {
        const preferred = routeColorByKey.get(r.routeKey);
        const color =
          preferred && !usedFocusColors.has(preferred)
            ? preferred
            : pickRoutePaletteColor(r.routeKey, usedFocusColors);
        usedFocusColors.add(color);
        focusRouteColors.set(r.routeKey, color);
      }

      for (let rIdx = 0; rIdx < focusedRoutes.length; rIdx += 1) {
        const route = focusedRoutes[rIdx];
        const color = focusRouteColors.get(route.routeKey) ?? STAGE_ROUTE_PALETTE[0];
        for (let i = 0; i < route.stationIds.length - 1; i += 1) {
          const fromId = route.stationIds[i];
          const toId = route.stationIds[i + 1];
          const edgeKey = `${fromId}->${toId}`;
          const fromCard = cardById.get(fromId);
          const toCard = cardById.get(toId);
          if (!fromCard || !toCard) continue;
          const { corridor, corridorKind } = corridorFor(fromCard, toCard, `focus:${route.bandRuleId}`);
          focusedSpecs.push({
            key: `focus::${route.routeKey}::${edgeKey}`,
            edgeKey,
            fromId,
            toId,
            corridor,
            corridorKind,
            orderHint: rIdx,
            color,
            routeKey: route.routeKey,
            kind: activeKindFor(fromCard, toCard),
            active: true,
            orderIndex: i,
            flowCount: route.count,
            bandRuleId: route.bandRuleId,
          });
        }
      }

      const laidFocused = layoutWireSpecs(focusedSpecs, cardById);
      for (const route of focusedRoutes) {
        const routeWires: StageWire[] = [];
        for (let i = 0; i < route.stationIds.length - 1; i += 1) {
          const edgeKey = `${route.stationIds[i]}->${route.stationIds[i + 1]}`;
          const w = laidFocused.get(`focus::${route.routeKey}::${edgeKey}`);
          if (w) {
            const entry: StageWire = {
              ...w,
              id: `focus::${route.routeKey}::${edgeKey}`,
              edgeKey,
              active: true,
              bandRuleId: route.bandRuleId,
            };
            routeWires.push(entry);
            activeWires.push(entry);
          }
        }
        focusedWireMapByRoute.set(route.routeKey, routeWires);
      }
    }

    const flowRoutes: Record<string, StageFlowRoute> = {};
    for (const bf of bandFlows) {
      const route = bandRouteMapAll.get(bf.routeKey);
      if (!route) continue;
      const color = routeColorByKey.get(route.routeKey) ?? STAGE_ROUTE_PALETTE[0];
      const focusedWires = focusedWireMapByRoute.get(route.routeKey);
      const segKeys = staticKeyPerRouteSeg.get(route.routeKey) ?? [];

      let routeWires: StageWire[] = [];
      if (focusedWires && focusedWires.length === route.edgeKeys.length) {
        routeWires = focusedWires;
      } else {
        for (let i = 0; i < route.edgeKeys.length; i += 1) {
          const edgeKey = route.edgeKeys[i];
          const staticWire = staticWireMap.get(segKeys[i] ?? '');
          const fromCard = cardById.get(route.stationIds[i]);
          const toCard = cardById.get(route.stationIds[i + 1]);
          if (!staticWire || !fromCard || !toCard) continue;
          routeWires.push({
            ...staticWire,
            id: edgeKey,
            edgeKey,
            color,
            routeKey: route.routeKey,
            kind: activeKindFor(fromCard, toCard),
            active: true,
            orderIndex: i,
            bandRuleId: route.bandRuleId,
          });
        }
      }

      if (routeWires.length === route.edgeKeys.length && routeWires.length > 0) {
        flowRoutes[bf.item.conn.flowId] = {
          flowId: bf.item.conn.flowId,
          routeKey: route.routeKey,
          color,
          isDirect: route.isDirect,
          isChained: route.isChained,
          stationIds: [...route.stationIds],
          edgeKeys: [...route.edgeKeys],
          wires: routeWires,
          segments: routeWires.map((w) => w.segment),
        };
      }
    }

    const focusedRoute = focusedBandFlow ? flowRoutes[focusedBandFlow.item.conn.flowId] ?? null : null;
    return {
      width,
      height,
      isChainedLayout,
      isRuleBanded: true,
      hasStaticExit,
      columnCaptions,
      apps,
      rules,
      relays,
      nodes,
      backgroundWires,
      inactiveWires,
      activeWires,
      activeSegments: focusedRoute ? focusedRoute.segments : [],
      activeStationIds: focusedRoute ? focusedRoute.stationIds : [],
      activeFlowId: focusedRoute ? focusedRoute.flowId : null,
      routeCount: allSortedRoutes.length,
      flowRoutes,
    };
  }

  const maxColH = Math.max(appColH, ruleColH, relayColH, nodeColH);
  const height = isCompactStage ? minHeight : Math.max(minHeight, topBound + maxColH + bottomPad);
  const bottomBound = height - bottomPad;

  let appBoxes: VerticalBox[];
  let ruleBoxes: VerticalBox[];
  let relayBoxes: VerticalBox[];
  let nodeBoxes: VerticalBox[];

  if (isCompactStage) {
    const appCenters = getCenters(orderedApps.length, APP_CENTERS);
    const ruleCenters = getCenters(orderedRules.length, RULE_CENTERS);
    const relayCenters =
      orderedRelays.length === 1 && orderedRules.length === 1
        ? [154]
        : getCenters(orderedRelays.length, RELAY_CENTERS_MULTI_RULE);

    appBoxes = orderedApps.map((_, idx) => {
      const h = appHeights[idx];
      const cy = appCenters[idx];
      return { y: Math.round(cy - h / 2), height: h, centerY: cy };
    });
    ruleBoxes = orderedRules.map((_, idx) => {
      const h = ruleHeights[idx];
      const cy = ruleCenters[idx];
      return { y: Math.round(cy - h / 2), height: h, centerY: cy };
    });
    relayBoxes = orderedRelays.map((_, idx) => {
      const h = relayHeights[idx];
      const cy = relayCenters[idx];
      return { y: Math.round(cy - h / 2), height: h, centerY: cy };
    });

    if (orderedNodes.length === 2 && orderedNodes[1].isDirect && isChainedLayout) {
      const h0 = nodeHeights[0];
      const h1 = nodeHeights[1];
      nodeBoxes = [
        { y: 36, height: h0, centerY: 36 + h0 / 2 },
        { y: 218, height: h1, centerY: 218 + h1 / 2 },
      ];
    } else if (orderedNodes.length === 2 && orderedNodes[1].isDirect && hasStaticExit) {
      const h0 = nodeHeights[0];
      const h1 = nodeHeights[1];
      nodeBoxes = [
        { y: 36, height: h0, centerY: 36 + h0 / 2 },
        { y: 242, height: h1, centerY: 242 + h1 / 2 },
      ];
    } else if (orderedNodes.length === 1 && (isChainedLayout || hasStaticExit)) {
      const h0 = nodeHeights[0];
      const y0 = orderedRules.length > 1 ? 36 : Math.round((height - h0) / 2);
      nodeBoxes = [{ y: y0, height: h0, centerY: y0 + h0 / 2 }];
    } else if (!isChainedLayout && !hasStaticExit) {
      const centers = getCenters(orderedNodes.length, NODE_CENTERS);
      nodeBoxes = orderedNodes.map((_, idx) => {
        const h = nodeHeights[idx];
        const cy = centers[idx];
        return { y: Math.round(cy - h / 2), height: h, centerY: cy };
      });
    } else {
      nodeBoxes = computeNonOverlappingVerticalBoxes(nodeHeights, topBound, bottomBound);
    }
  } else {
    // Tall / adaptive layout: stack the tallest driving column cleanly, then align the other
    // columns near their connected neighbor centroids so lines stay short and horizontal.
    const computeNeighborCentroids = (
      ids: readonly string[],
      neighborCenterById: ReadonlyMap<string, number>,
      getNeighbors: (route: RouteSummary) => { selfId: string | null; otherId: string | null },
    ): Array<number | null> => {
      const accum = new Map<string, { sum: number; weight: number }>();
      for (const route of routeMap.values()) {
        const { selfId, otherId } = getNeighbors(route);
        if (!selfId || !otherId) continue;
        const otherY = neighborCenterById.get(otherId);
        if (otherY === undefined) continue;
        const w = route.count;
        const prev = accum.get(selfId) ?? { sum: 0, weight: 0 };
        prev.sum += otherY * w;
        prev.weight += w;
        accum.set(selfId, prev);
      }
      return ids.map((id) => {
        const entry = accum.get(id);
        return entry && entry.weight > 0 ? entry.sum / entry.weight : null;
      });
    };

    if (appColH >= ruleColH && appColH >= nodeColH && appColH >= relayColH) {
      appBoxes = placeStackedColumnBoxes(appHeights, appGap, topBound, bottomBound);
      const appCenterById = new Map(orderedApps.map((e, i) => [e.id, appBoxes[i].centerY]));

      const ruleCentroids = computeNeighborCentroids(
        orderedRules.map((e) => e.id),
        appCenterById,
        (r) => ({ selfId: r.ruleId, otherId: r.appId }),
      );
      ruleBoxes = placeCardsNearTargets(ruleHeights, ruleCentroids, ruleGap, topBound, bottomBound);
      const ruleCenterById = new Map(orderedRules.map((e, i) => [e.id, ruleBoxes[i].centerY]));

      const relayCentroids = computeNeighborCentroids(
        orderedRelays.map((e) => e.id),
        ruleCenterById,
        (r) => ({ selfId: r.relayId, otherId: r.ruleId }),
      );
      relayBoxes = placeCardsNearTargets(relayHeights, relayCentroids, relayGap, topBound, bottomBound);
      const upstreamCenterById = new Map<string, number>([
        ...ruleCenterById.entries(),
        ...orderedRelays.map((e, i) => [e.id, relayBoxes[i].centerY] as const),
      ]);

      const nodeCentroids = computeNeighborCentroids(
        orderedNodes.map((e) => e.id),
        upstreamCenterById,
        (r) => ({ selfId: r.nodeId, otherId: r.relayId ?? r.ruleId }),
      );
      if (orderedRules.length === 1 && orderedRelays.length === 0 && nodeColH < bottomBound - topBound) {
        const singleRuleCenter = ruleBoxes[0]?.centerY ?? (topBound + bottomBound) / 2;
        const clusterTop = Math.max(topBound, Math.min(bottomBound - nodeColH, Math.round(singleRuleCenter - nodeColH / 2)));
        nodeBoxes = placeStackedColumnBoxes(nodeHeights, nodeGap, clusterTop, clusterTop + nodeColH);
      } else {
        nodeBoxes = placeCardsNearTargets(nodeHeights, nodeCentroids, nodeGap, topBound, bottomBound);
      }
    } else if (nodeColH >= ruleColH && nodeColH >= relayColH) {
      nodeBoxes = placeStackedColumnBoxes(nodeHeights, nodeGap, topBound, bottomBound);
      const nodeCenterById = new Map(orderedNodes.map((e, i) => [e.id, nodeBoxes[i].centerY]));

      const relayCentroids = computeNeighborCentroids(
        orderedRelays.map((e) => e.id),
        nodeCenterById,
        (r) => ({ selfId: r.relayId, otherId: r.nodeId }),
      );
      relayBoxes = placeCardsNearTargets(relayHeights, relayCentroids, relayGap, topBound, bottomBound);
      const downstreamCenterById = new Map<string, number>([
        ...nodeCenterById.entries(),
        ...orderedRelays.map((e, i) => [e.id, relayBoxes[i].centerY] as const),
      ]);

      const ruleCentroids = computeNeighborCentroids(
        orderedRules.map((e) => e.id),
        downstreamCenterById,
        (r) => ({ selfId: r.ruleId, otherId: r.relayId ?? r.nodeId }),
      );
      ruleBoxes = placeCardsNearTargets(ruleHeights, ruleCentroids, ruleGap, topBound, bottomBound);
      const ruleCenterById = new Map(orderedRules.map((e, i) => [e.id, ruleBoxes[i].centerY]));

      const appCentroids = computeNeighborCentroids(
        orderedApps.map((e) => e.id),
        ruleCenterById,
        (r) => ({ selfId: r.appId, otherId: r.ruleId }),
      );
      appBoxes = placeCardsNearTargets(appHeights, appCentroids, appGap, topBound, bottomBound);
    } else {
      ruleBoxes = placeStackedColumnBoxes(ruleHeights, ruleGap, topBound, bottomBound);
      const ruleCenterById = new Map(orderedRules.map((e, i) => [e.id, ruleBoxes[i].centerY]));

      const appCentroids = computeNeighborCentroids(
        orderedApps.map((e) => e.id),
        ruleCenterById,
        (r) => ({ selfId: r.appId, otherId: r.ruleId }),
      );
      appBoxes = placeCardsNearTargets(appHeights, appCentroids, appGap, topBound, bottomBound);

      const relayCentroids = computeNeighborCentroids(
        orderedRelays.map((e) => e.id),
        ruleCenterById,
        (r) => ({ selfId: r.relayId, otherId: r.ruleId }),
      );
      relayBoxes = placeCardsNearTargets(relayHeights, relayCentroids, relayGap, topBound, bottomBound);
      const upstreamCenterById = new Map<string, number>([
        ...ruleCenterById.entries(),
        ...orderedRelays.map((e, i) => [e.id, relayBoxes[i].centerY] as const),
      ]);

      const nodeCentroids = computeNeighborCentroids(
        orderedNodes.map((e) => e.id),
        upstreamCenterById,
        (r) => ({ selfId: r.nodeId, otherId: r.relayId ?? r.ruleId }),
      );
      if (orderedRules.length === 1 && orderedRelays.length === 0 && nodeColH < bottomBound - topBound) {
        const singleRuleCenter = ruleBoxes[0]?.centerY ?? (topBound + bottomBound) / 2;
        const clusterTop = Math.max(topBound, Math.min(bottomBound - nodeColH, Math.round(singleRuleCenter - nodeColH / 2)));
        nodeBoxes = placeStackedColumnBoxes(nodeHeights, nodeGap, clusterTop, clusterTop + nodeColH);
      } else {
        nodeBoxes = placeCardsNearTargets(nodeHeights, nodeCentroids, nodeGap, topBound, bottomBound);
      }
    }
  }

  const focusedStationSet = new Set<string>();
  if (focusedFlow) {
    for (const id of focusedFlow.stationIds) focusedStationSet.add(id);
  }

  const apps: StageColumnCard[] = orderedApps.map((entry, idx) => {
    const box = appBoxes[idx];
    return {
      id: entry.id,
      column: 'app',
      label: entry.label,
      count: entry.count,
      iconId: entry.iconId ?? null,
      x: appX,
      y: box.y,
      width: appW,
      height: box.height,
      centerY: box.centerY,
      active: focusedStationSet.has(entry.id),
    };
  });

  const rules: StageColumnCard[] = orderedRules.map((entry, idx) => {
    const box = ruleBoxes[idx];
    return {
      id: entry.id,
      column: 'rule',
      label: entry.label,
      count: entry.count,
      x: ruleX,
      y: box.y,
      width: ruleW,
      height: box.height,
      centerY: box.centerY,
      active: focusedStationSet.has(entry.id),
    };
  });

  const relays: StageColumnCard[] = orderedRelays.map((entry, idx) => {
    const box = relayBoxes[idx];
    return {
      id: entry.id,
      column: 'relay',
      label: entry.label,
      count: entry.count,
      rawNodeName: entry.rawNodeName,
      isDirect: false,
      x: relayX,
      y: box.y,
      width: relayW,
      height: box.height,
      centerY: box.centerY,
      active: focusedStationSet.has(entry.id),
    };
  });

  const nodes: StageColumnCard[] = orderedNodes.map((entry, idx) => {
    const box = nodeBoxes[idx];
    const isChainedDirectCard = Boolean(isChainedLayout && entry.isDirect);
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
      x: nodeX,
      y: box.y,
      width: nodeW,
      height: box.height,
      centerY: box.centerY,
      active: focusedStationSet.has(entry.id),
    };
  });

  const cardById = new Map<string, StageColumnCard>();
  for (const c of apps) cardById.set(c.id, c);
  for (const c of rules) cardById.set(c.id, c);
  for (const c of relays) cardById.set(c.id, c);
  for (const c of nodes) cardById.set(c.id, c);

  // Sort unique routes top-to-bottom by visual station Y so adjacent routes get maximum-contrast colors
  const sortedRoutes = Array.from(routeMap.values()).sort((a, b) => {
    const ay = cardById.get(a.appId)?.centerY ?? 0;
    const by = cardById.get(b.appId)?.centerY ?? 0;
    if (ay !== by) return ay - by;
    const ry = cardById.get(a.ruleId)?.centerY ?? 0;
    const bry = cardById.get(b.ruleId)?.centerY ?? 0;
    if (ry !== bry) return ry - bry;
    const ny = cardById.get(a.nodeId)?.centerY ?? 0;
    const bny = cardById.get(b.nodeId)?.centerY ?? 0;
    if (ny !== bny) return ny - bny;
    return a.routeKey.localeCompare(b.routeKey);
  });

  const isSparseRouteMode = sortedRoutes.length <= STAGE_ROUTE_PALETTE.length;

  // Assign end-to-end traceable color per route:
  // - Sparse (<= 12 unique routes): every unique route gets its own distinct palette color AND parallel staggered lane.
  // - Dense (> 12 unique routes, e.g. 100 apps): color each route end-to-end by its destination branch
  //   (node / relay+node, or rule when single-node) so every app->rule wire matches its rule->node wire
  //   while keeping the Rule->Node corridor super crisp without 100 overlapping lines!
  const routeColorByKey = new Map<string, string>();
  const routeBranchKeyByRoute = new Map<string, string>();

  if (isSparseRouteMode) {
    for (let i = 0; i < sortedRoutes.length; i += 1) {
      const route = sortedRoutes[i];
      routeColorByKey.set(route.routeKey, STAGE_ROUTE_PALETTE[i % STAGE_ROUTE_PALETTE.length]);
      routeBranchKeyByRoute.set(route.routeKey, route.routeKey);
    }
  } else {
    const useDestinationBranch =
      orderedNodes.length >= 2 || (isChainedLayout && orderedRelays.length + orderedNodes.length >= 2);
    const useRuleBranch = !useDestinationBranch && orderedRules.length >= 2;

    const branchOrderKeys: string[] = [];
    const seenBranches = new Set<string>();
    const branchKeyFor = (route: RouteSummary): string => {
      if (useDestinationBranch) {
        return route.relayId ? `${route.relayId}|${route.nodeId}` : route.nodeId;
      }
      if (useRuleBranch) {
        return route.ruleId;
      }
      return route.appId;
    };

    // Order branch keys by destination card Y so adjacent nodes/rules always receive maximum-contrast colors
    const branchWithY: Array<{ branchKey: string; y: number }> = [];
    for (const route of sortedRoutes) {
      const bk = branchKeyFor(route);
      routeBranchKeyByRoute.set(route.routeKey, bk);
      if (!seenBranches.has(bk)) {
        seenBranches.add(bk);
        const anchorId = useDestinationBranch
          ? route.nodeId
          : useRuleBranch
            ? route.ruleId
            : route.appId;
        branchWithY.push({ branchKey: bk, y: cardById.get(anchorId)?.centerY ?? 0 });
      }
    }
    branchWithY.sort((a, b) => (a.y !== b.y ? a.y - b.y : a.branchKey.localeCompare(b.branchKey)));
    for (const item of branchWithY) branchOrderKeys.push(item.branchKey);

    const branchColor = new Map<string, string>();
    for (let i = 0; i < branchOrderKeys.length; i += 1) {
      branchColor.set(branchOrderKeys[i], STAGE_ROUTE_PALETTE[i % STAGE_ROUTE_PALETTE.length]);
    }
    for (const route of sortedRoutes) {
      const bk = routeBranchKeyByRoute.get(route.routeKey) ?? route.routeKey;
      routeColorByKey.set(route.routeKey, branchColor.get(bk) ?? STAGE_ROUTE_PALETTE[0]);
    }
  }

  // 1. Build deduplicated quiet background topology wires (used whenever animations or card focus are active)
  const bgSpecMap = new Map<string, WireLayoutSpec>();
  for (let rIdx = 0; rIdx < sortedRoutes.length; rIdx += 1) {
    const route = sortedRoutes[rIdx];
    const color = routeColorByKey.get(route.routeKey);
    for (let i = 0; i < route.stationIds.length - 1; i += 1) {
      const fromId = route.stationIds[i];
      const toId = route.stationIds[i + 1];
      const edgeKey = `${fromId}->${toId}`;
      const existing = bgSpecMap.get(edgeKey);
      if (existing) {
        existing.flowCount = (existing.flowCount ?? 0) + route.count;
        continue;
      }
      const fromCard = cardById.get(fromId);
      const toCard = cardById.get(toId);
      if (!fromCard || !toCard) continue;
      const { corridor, corridorKind } = corridorFor(fromCard, toCard);
      bgSpecMap.set(edgeKey, {
        key: edgeKey,
        edgeKey,
        fromId,
        toId,
        corridor,
        corridorKind,
        orderHint: rIdx,
        color,
        kind: baseKindFor(fromCard, toCard),
        active: false,
        orderIndex: i,
        flowCount: route.count,
      });
    }
  }
  const bgWireMap = layoutWireSpecs(Array.from(bgSpecMap.values()), cardById);
  const backgroundWires = Array.from(bgWireMap.values());

  // 2. Build traceable static route wires (inactiveWires)
  //    - Sparse mode (<= 12 routes): one staggered colored lane per route per segment.
  //    - Dense mode (> 12 routes): one colored lane per (edge, branchColorKey) when each app->rule
  //      maps cleanly to its branch; when a dense unified mesh fans every app across many rules &
  //      nodes (e.g. 4 apps x 6 rules x 6 nodes), deduplicate multi-branch app->rule edges to one
  //      app-colored wire per edge so the left corridor never tangles into 100 stacked lines.
  const appRuleBranchSets = new Map<string, Set<string>>();
  if (!isSparseRouteMode) {
    for (const route of sortedRoutes) {
      const bk = routeBranchKeyByRoute.get(route.routeKey) ?? route.routeKey;
      const appRuleEdge = `${route.stationIds[0]}->${route.stationIds[1]}`;
      let set = appRuleBranchSets.get(appRuleEdge);
      if (!set) {
        set = new Set();
        appRuleBranchSets.set(appRuleEdge, set);
      }
      set.add(bk);
    }
  }
  const totalBranchAppRuleSpecs = Array.from(appRuleBranchSets.values()).reduce((acc, s) => acc + s.size, 0);
  const collapseMultiBranchAppEdges = !isSparseRouteMode && totalBranchAppRuleSpecs > 40;
  const appColorById = new Map<string, string>();
  if (collapseMultiBranchAppEdges) {
    for (let i = 0; i < orderedApps.length; i += 1) {
      appColorById.set(orderedApps[i].id, STAGE_ROUTE_PALETTE[i % STAGE_ROUTE_PALETTE.length]);
    }
  }

  const staticSpecMap = new Map<string, WireLayoutSpec>();
  const staticKeyPerRouteSeg = new Map<string, string[]>();

  for (let rIdx = 0; rIdx < sortedRoutes.length; rIdx += 1) {
    const route = sortedRoutes[rIdx];
    const color = routeColorByKey.get(route.routeKey) ?? STAGE_ROUTE_PALETTE[0];
    const branchKey = routeBranchKeyByRoute.get(route.routeKey) ?? route.routeKey;
    const segKeys: string[] = [];

    for (let i = 0; i < route.stationIds.length - 1; i += 1) {
      const fromId = route.stationIds[i];
      const toId = route.stationIds[i + 1];
      const edgeKey = `${fromId}->${toId}`;
      const fromCard = cardById.get(fromId);
      const toCard = cardById.get(toId);
      if (!fromCard || !toCard) continue;
      const collapseLeftEdge =
        collapseMultiBranchAppEdges &&
        i === 0 &&
        (appRuleBranchSets.get(edgeKey)?.size ?? 0) > 1;
      const specKey = isSparseRouteMode
        ? `${route.routeKey}::${edgeKey}`
        : collapseLeftEdge
          ? `appEdge::${edgeKey}`
          : `${branchKey}::${edgeKey}`;
      segKeys.push(specKey);

      const existing = staticSpecMap.get(specKey);
      if (existing) {
        existing.flowCount = (existing.flowCount ?? 0) + route.count;
        continue;
      }
      const { corridor, corridorKind } = corridorFor(fromCard, toCard);
      const toAnchorY = cardById.get(route.nodeId)?.centerY ?? toCard.centerY;
      staticSpecMap.set(specKey, {
        key: specKey,
        edgeKey,
        fromId,
        toId,
        corridor,
        corridorKind,
        orderHint: isSparseRouteMode ? rIdx : collapseLeftEdge ? rIdx : toAnchorY * 1000 + rIdx,
        color: collapseLeftEdge ? (appColorById.get(fromId) ?? color) : color,
        routeKey: isSparseRouteMode ? route.routeKey : collapseLeftEdge ? fromId : branchKey,
        kind: baseKindFor(fromCard, toCard),
        active: false,
        orderIndex: i,
        flowCount: route.count,
      });
    }
    staticKeyPerRouteSeg.set(route.routeKey, segKeys);
  }

  const staticWireMap = layoutWireSpecs(Array.from(staticSpecMap.values()), cardById);
  const inactiveWires: StageWire[] = [];
  for (const [specKey, wire] of staticWireMap.entries()) {
    inactiveWires.push({
      ...wire,
      id: specKey,
      edgeKey: wire.edgeKey ?? wire.id,
      active: false,
    });
  }

  // 3. Build focused route wires (when user explicitly tapped a card)
  const activeWires: StageWire[] = [];
  const focusedWireMapByRoute = new Map<string, StageWire[]>();
  if (focusedRouteKeys.size > 0) {
    const focusedRoutes = sortedRoutes.filter((r) => focusedRouteKeys.has(r.routeKey));
    const focusedSpecs: WireLayoutSpec[] = [];
    const usedFocusColors = new Set<string>();
    const focusRouteColors = new Map<string, string>();
    for (const r of focusedRoutes) {
      const preferred = routeColorByKey.get(r.routeKey);
      const color =
        preferred && !usedFocusColors.has(preferred)
          ? preferred
          : pickRoutePaletteColor(r.routeKey, usedFocusColors);
      usedFocusColors.add(color);
      focusRouteColors.set(r.routeKey, color);
    }

    for (let rIdx = 0; rIdx < focusedRoutes.length; rIdx += 1) {
      const route = focusedRoutes[rIdx];
      const color = focusRouteColors.get(route.routeKey) ?? STAGE_ROUTE_PALETTE[0];
      for (let i = 0; i < route.stationIds.length - 1; i += 1) {
        const fromId = route.stationIds[i];
        const toId = route.stationIds[i + 1];
        const edgeKey = `${fromId}->${toId}`;
        const fromCard = cardById.get(fromId);
        const toCard = cardById.get(toId);
        if (!fromCard || !toCard) continue;
        const { corridor, corridorKind } = corridorFor(fromCard, toCard);
        focusedSpecs.push({
          key: `focus::${route.routeKey}::${edgeKey}`,
          edgeKey,
          fromId,
          toId,
          corridor,
          corridorKind,
          orderHint: rIdx,
          color,
          routeKey: route.routeKey,
          kind: activeKindFor(fromCard, toCard),
          active: true,
          orderIndex: i,
          flowCount: route.count,
        });
      }
    }

    const laidFocused = layoutWireSpecs(focusedSpecs, cardById);
    for (const route of focusedRoutes) {
      const routeWires: StageWire[] = [];
      for (let i = 0; i < route.stationIds.length - 1; i += 1) {
        const edgeKey = `${route.stationIds[i]}->${route.stationIds[i + 1]}`;
        const w = laidFocused.get(`focus::${route.routeKey}::${edgeKey}`);
        if (w) {
          const entry: StageWire = { ...w, id: `focus::${route.routeKey}::${edgeKey}`, edgeKey, active: true };
          routeWires.push(entry);
          activeWires.push(entry);
        }
      }
      focusedWireMapByRoute.set(route.routeKey, routeWires);
    }
  }

  // 4. Build per-request flowRoutes for EVERY staged flow so every new request can animate along its own route
  const flowRoutes: Record<string, StageFlowRoute> = {};
  for (const item of enriched) {
    const route = routeMap.get(item.routeKey);
    if (!route) continue;
    const color = routeColorByKey.get(route.routeKey) ?? STAGE_ROUTE_PALETTE[0];
    const focusedWires = focusedWireMapByRoute.get(route.routeKey);
    const segKeys = staticKeyPerRouteSeg.get(route.routeKey) ?? [];

    let routeWires: StageWire[] = [];
    if (focusedWires && focusedWires.length === route.edgeKeys.length) {
      routeWires = focusedWires;
    } else {
      for (let i = 0; i < route.edgeKeys.length; i += 1) {
        const edgeKey = route.edgeKeys[i];
        const staticWire = staticWireMap.get(segKeys[i] ?? '') ?? bgWireMap.get(edgeKey);
        const fromCard = cardById.get(route.stationIds[i]);
        const toCard = cardById.get(route.stationIds[i + 1]);
        if (!staticWire || !fromCard || !toCard) continue;
        routeWires.push({
          ...staticWire,
          id: edgeKey,
          edgeKey,
          color,
          routeKey: route.routeKey,
          kind: activeKindFor(fromCard, toCard),
          active: true,
          orderIndex: i,
        });
      }
    }

    if (routeWires.length === route.edgeKeys.length && routeWires.length > 0) {
      flowRoutes[item.conn.flowId] = {
        flowId: item.conn.flowId,
        routeKey: route.routeKey,
        color,
        isDirect: route.isDirect,
        isChained: route.isChained,
        stationIds: [...route.stationIds],
        edgeKeys: [...route.edgeKeys],
        wires: routeWires,
        segments: routeWires.map((w) => w.segment),
      };
    }
  }

  const focusedRoute = focusedFlow ? flowRoutes[focusedFlow.conn.flowId] ?? null : null;
  const activeSegments: CubicSegment[] = focusedRoute ? focusedRoute.segments : [];
  const activeStationIds: string[] = focusedRoute ? focusedRoute.stationIds : [];
  const activeFlowId: string | null = focusedRoute ? focusedRoute.flowId : null;

  return {
    width,
    height,
    isChainedLayout,
    isRuleBanded: false,
    hasStaticExit,
    columnCaptions,
    apps,
    rules,
    relays,
    nodes,
    backgroundWires,
    inactiveWires,
    activeWires,
    activeSegments,
    activeStationIds,
    activeFlowId,
    routeCount: sortedRoutes.length,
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

/**
 * Resolve the single-connection throughput (B/s) sampled when a trip departs to lock
 * constant movement speed and gait cadence across the entire outbound -> waiting -> returning trip:
 * - Uses active upload + download throughput (up + down) so upload-only starts,
 *   download-heavy subsequent trips, and bidirectional flows start at their real pace.
 * - Returns null when neither direction has an explicit or byte-delta rate yet
 *   (uses the neutral 1200ms/segment baseline).
 */
export function resolveTripStartRateBps(
  downBps: number | null,
  upBps: number | null,
): number | null {
  const d = validRateBps(downBps);
  const u = validRateBps(upBps);
  if (d === null && u === null) return null;
  return (d ?? 0) + (u ?? 0);
}

/**
 * Evaluate constant-speed progress and locked speed telemetry for a stage run at timestamp nowMs.
 * Because each trip locks its speed at departure and never changes mid-trip or on return start,
 * progress and gait cadence advance strictly linearly with zero acceleration, deceleration,
 * teleporting, or direction reversal.
 */
export function evaluateStageRunMotion(
  run: Pick<
    StageAnimationRun,
    | 'phase'
    | 'phaseStartedAtMs'
    | 'speedMultiplier'
    | 'lockedSegmentDurationMs'
    | 'effectiveRateBps'
    | 'outboundDurationMs'
    | 'returnDurationMs'
    | 'reducedMotion'
    | 'segments'
  >,
  nowMs: number,
  options: { reducedMotion?: boolean } = {},
): StageRunMotionState {
  const reducedMotion = Boolean(options.reducedMotion || run.reducedMotion);
  const segCount = Math.max(1, run.segments.length);
  const lockedSpeed = reducedMotion ? 1 : Math.max(0.01, run.speedMultiplier || 1);
  const lockedSegDurationMs = reducedMotion
    ? REDUCED_MOTION_LEG_DURATION_MS
    : run.lockedSegmentDurationMs > 0
      ? run.lockedSegmentDurationMs
      : Math.round(STAGE_BASE_SEGMENT_DURATION_MS / lockedSpeed);

  if (run.phase === 'waiting') {
    return {
      progress: 0,
      speedMultiplier: lockedSpeed,
      segmentDurationMs: lockedSegDurationMs,
      effectiveRateBps: reducedMotion ? null : run.effectiveRateBps,
    };
  }

  if (!Number.isFinite(nowMs) || nowMs < run.phaseStartedAtMs) {
    return {
      progress: -1,
      speedMultiplier: lockedSpeed,
      segmentDurationMs: lockedSegDurationMs,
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

  const legDurationMs =
    run.phase === 'returning' ? run.returnDurationMs : run.outboundDurationMs;
  const effectiveLegMs =
    legDurationMs > 0 ? legDurationMs : Math.round(lockedSegDurationMs * segCount);

  return {
    progress: effectiveLegMs > 0 ? (nowMs - run.phaseStartedAtMs) / effectiveLegMs : 1,
    speedMultiplier: lockedSpeed,
    segmentDurationMs: lockedSegDurationMs,
    effectiveRateBps: run.effectiveRateBps,
  };
}

function lockRunTripSpeed(run: StageAnimationRun, rateBps: number | null): void {
  if (run.reducedMotion) {
    run.effectiveRateBps = null;
    run.speedMultiplier = 1;
    run.lockedSegmentDurationMs = REDUCED_MOTION_LEG_DURATION_MS;
    run.outboundDurationMs = REDUCED_MOTION_LEG_DURATION_MS;
    run.returnDurationMs = REDUCED_MOTION_LEG_DURATION_MS;
    return;
  }
  const segCount = Math.max(1, run.segments.length);
  const segmentDurationMs = getStageAnimationSegmentDurationMs(rateBps);
  const legDurationMs = getStageAnimationLegDurationMs(segCount, rateBps);
  run.effectiveRateBps = rateBps;
  run.lockedSegmentDurationMs = Math.round(segmentDurationMs);
  run.speedMultiplier = getStageAnimationSpeedMultiplier(rateBps);
  run.outboundDurationMs = legDurationMs;
  run.returnDurationMs = legDurationMs;
}

function beginReturnPhase(run: StageAnimationRun, startedAtMs: number): void {
  run.phase = 'returning';
  run.phaseStartedAtMs = startedAtMs;
  run.returnBaselineDownloadBytes = run.lastObservedDownloadBytes;
  run.returnBaselineUploadBytes = run.lastObservedUploadBytes;
  run.continueTransferring =
    !run.flowClosed && (run.lastThroughputDownBps > 0 || run.lastThroughputUpBps > 0);
  // Keep this trip's locked speed (speedMultiplier, lockedSegmentDurationMs, effectiveRateBps,
  // outboundDurationMs, returnDurationMs) strictly unchanged across outbound and return.
}

function beginNextOutboundTrip(
  run: StageAnimationRun,
  startedAtMs: number,
  reducedMotion = false,
): void {
  run.phase = 'outbound';
  run.tripCount += 1;
  run.phaseStartedAtMs = startedAtMs;
  if (reducedMotion) {
    run.reducedMotion = true;
  }
  run.baselineDownloadBytes = run.lastObservedDownloadBytes;
  run.returnBaselineDownloadBytes = run.lastObservedDownloadBytes;
  run.returnBaselineUploadBytes = run.lastObservedUploadBytes;
  run.returnReady = false;
  run.continueTransferring = false;
  lockRunTripSpeed(run, resolveTripStartRateBps(run.resolvedDownBps, run.resolvedUpBps));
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
    const tripStartRate = resolveTripStartRateBps(explicitDown, explicitUp);
    const lockedSegmentDurationMs = reducedMotion
      ? REDUCED_MOTION_LEG_DURATION_MS
      : Math.round(getStageAnimationSegmentDurationMs(tripStartRate));
    const initialSpeedMultiplier = reducedMotion
      ? 1
      : getStageAnimationSpeedMultiplier(tripStartRate);
    const lockedLegDurationMs = reducedMotion
      ? REDUCED_MOTION_LEG_DURATION_MS
      : getStageAnimationLegDurationMs(route.segments.length, tripStartRate);
    const returnReady = hasConnectionReturnData(flow, 0);

    const run: StageAnimationRun = {
      runId: state.nextRunId++,
      flowId: route.flowId,
      phase: 'outbound',
      tripCount: 1,
      phaseStartedAtMs: startAt,
      startedAtMs: startAt,
      reducedMotion,
      speedMultiplier: initialSpeedMultiplier,
      lockedSegmentDurationMs,
      effectiveRateBps: reducedMotion ? null : tripStartRate,
      outboundDurationMs: lockedLegDurationMs,
      returnDurationMs: lockedLegDurationMs,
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
        }
      }

      // Intentionally do NOT modify the current trip's locked speed during outbound, waiting,
      // or returning; resolvedDownBps/resolvedUpBps are sampled only when a new trip departs.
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
        const legDurationMs = isReduced ? REDUCED_MOTION_LEG_DURATION_MS : run.outboundDurationMs;
        const endMs = run.phaseStartedAtMs + legDurationMs;
        const transitionAtMs = nowMs - endMs <= 120 ? endMs : nowMs;
        if (run.returnReady) {
          beginReturnPhase(run, transitionAtMs);
          nextRuns.push(run);
        } else if (run.flowClosed) {
          // Flow disappeared before any return data arrived; finish cleanly upon arrival.
          continue;
        } else {
          run.phase = 'waiting';
          run.phaseStartedAtMs = transitionAtMs;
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
          const legDurationMs = isReduced ? REDUCED_MOTION_LEG_DURATION_MS : run.returnDurationMs;
          const endMs = run.phaseStartedAtMs + legDurationMs;
          const transitionAtMs = nowMs - endMs <= 120 ? endMs : nowMs;
          beginNextOutboundTrip(run, transitionAtMs, isReduced);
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
  routeKey: string;
  color: string;
  segments: CubicSegment[];
  stationIds: string[];
  edgeKeys: string[];
  wires: StageWire[];
} | null {
  const staged = model.flowRoutes[run.flowId];
  if (staged && staged.segments.length > 0) {
    return {
      routeKey: staged.routeKey,
      color: staged.color,
      segments: staged.segments,
      stationIds: staged.stationIds,
      edgeKeys: staged.edgeKeys,
      wires: staged.wires,
    };
  }

  const cardById = new Map<string, StageColumnCard>();
  const cardByBandCanonical = new Map<string, StageColumnCard>();
  const cardByCanonical = new Map<string, StageColumnCard>();
  const registerLookup = (c: StageColumnCard) => {
    cardById.set(c.id, c);
    if (c.canonicalId) {
      if (c.bandRuleId) cardByBandCanonical.set(`${c.bandRuleId}::${c.canonicalId}`, c);
      if (!cardByCanonical.has(c.canonicalId)) cardByCanonical.set(c.canonicalId, c);
    }
  };
  for (const c of model.apps) registerLookup(c);
  for (const c of model.rules) registerLookup(c);
  for (const c of model.relays) registerLookup(c);
  for (const c of model.nodes) registerLookup(c);

  const ruleHint = run.stationIds[1];
  const cards: StageColumnCard[] = [];
  for (const id of run.stationIds) {
    const baseId = id.includes('@@') ? id.slice(0, id.indexOf('@@')) : id;
    const card =
      cardById.get(id) ??
      (ruleHint ? cardByBandCanonical.get(`${ruleHint}::${baseId}`) : undefined) ??
      cardById.get(baseId) ??
      cardByCanonical.get(baseId);
    if (!card) return null;
    cards.push(card);
  }
  if (cards.length < 2) return null;

  const resolvedStationIds = cards.map((c) => c.id);
  const routeKey = resolvedStationIds.join('|');
  const fallbackColor = run.wires[0]?.color ?? pickRoutePaletteColor(routeKey);

  const existingWireByEdge = new Map<string, StageWire>();
  for (const w of model.backgroundWires) existingWireByEdge.set(w.edgeKey ?? w.id, w);
  for (const w of model.inactiveWires) existingWireByEdge.set(w.edgeKey ?? w.id, w);
  for (const w of model.activeWires) existingWireByEdge.set(w.edgeKey ?? w.id, w);

  const segments: CubicSegment[] = [];
  const edgeKeys: string[] = [];
  const wires: StageWire[] = [];

  for (let i = 0; i < cards.length - 1; i += 1) {
    const from = cards[i];
    const to = cards[i + 1];
    const key = `${from.id}->${to.id}`;
    const existing = existingWireByEdge.get(key);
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
        edgeKey: key,
        routeKey,
        color: fallbackColor,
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
        edgeKey: key,
        routeKey,
        color: fallbackColor,
        d: built.d,
        segment: built.segment,
        kind,
        active: true,
        orderIndex: i,
      });
    }
  }

  return {
    routeKey,
    color: fallbackColor,
    segments,
    stationIds: resolvedStationIds,
    edgeKeys,
    wires,
  };
}

/**
 * Compute per-route end-to-end distinct colors and parallel staggered wire geometry for all
 * currently active animation runs so multiple active routes sharing any segment never collapse
 * into one overlapping line and every dog/crab rides directly on its own colored track.
 */
export function buildActiveRunLayouts(
  runs: readonly StageAnimationRun[],
  model: ConnectionsStageModel,
): ActiveRunsLayoutResult {
  const byRunId = new Map<number, ActiveRunRouteLayout>();
  const wires: ActiveRouteWireEntry[] = [];
  const activeEdgeKeys = new Set<string>();
  if (runs.length === 0) {
    return { byRunId, wires, activeEdgeKeys };
  }

  const cardById = new Map<string, StageColumnCard>();
  const cardByBandCanonical = new Map<string, StageColumnCard>();
  const cardByCanonical = new Map<string, StageColumnCard>();
  const registerLookup = (c: StageColumnCard) => {
    cardById.set(c.id, c);
    if (c.canonicalId) {
      if (c.bandRuleId) cardByBandCanonical.set(`${c.bandRuleId}::${c.canonicalId}`, c);
      if (!cardByCanonical.has(c.canonicalId)) cardByCanonical.set(c.canonicalId, c);
    }
  };
  for (const c of model.apps) registerLookup(c);
  for (const c of model.rules) registerLookup(c);
  for (const c of model.relays) registerLookup(c);
  for (const c of model.nodes) registerLookup(c);

  interface RouteGroup {
    routeKey: string;
    bandRuleId?: string;
    stationIds: string[];
    edgeKeys: string[];
    preferredColor: string | null;
    firstRunId: number;
    runIds: number[];
    originY: number;
    destY: number;
  }

  const routeGroups = new Map<string, RouteGroup>();
  const resolvedPerRun: Array<{ run: StageAnimationRun; routeKey: string; stationIds: string[]; edgeKeys: string[] }> = [];

  for (const run of runs) {
    const staged = model.flowRoutes[run.flowId];
    const rawStationIds = staged && staged.stationIds.length >= 2 ? staged.stationIds : run.stationIds;
    if (rawStationIds.length < 2) continue;
    const ruleHint = rawStationIds[1];
    const stationIds: string[] = [];
    let allPresent = true;
    for (const sid of rawStationIds) {
      const baseId = sid.includes('@@') ? sid.slice(0, sid.indexOf('@@')) : sid;
      const card =
        cardById.get(sid) ??
        (ruleHint ? cardByBandCanonical.get(`${ruleHint}::${baseId}`) : undefined) ??
        cardById.get(baseId) ??
        cardByCanonical.get(baseId);
      if (!card) {
        allPresent = false;
        break;
      }
      stationIds.push(card.id);
    }
    if (!allPresent) continue;

    const routeKey = stationIds.join('|');
    const edgeKeys: string[] = [];
    for (let i = 0; i < stationIds.length - 1; i += 1) {
      edgeKeys.push(`${stationIds[i]}->${stationIds[i + 1]}`);
    }
    resolvedPerRun.push({ run, routeKey, stationIds, edgeKeys });

    const existing = routeGroups.get(routeKey);
    if (existing) {
      existing.runIds.push(run.runId);
      if (run.runId < existing.firstRunId) existing.firstRunId = run.runId;
    } else {
      const originCard = cardById.get(stationIds[0]);
      const ruleCard = cardById.get(stationIds[1]);
      const destCard = cardById.get(stationIds[stationIds.length - 1]);
      routeGroups.set(routeKey, {
        routeKey,
        bandRuleId: model.isRuleBanded ? (ruleCard?.bandRuleId ?? ruleCard?.id) : undefined,
        stationIds,
        edgeKeys,
        preferredColor: run.wires[0]?.color ?? staged?.color ?? null,
        firstRunId: run.runId,
        runIds: [run.runId],
        originY: originCard?.centerY ?? 0,
        destY: destCard?.centerY ?? 0,
      });
    }
  }

  if (routeGroups.size === 0) {
    return { byRunId, wires, activeEdgeKeys };
  }

  // Assign guaranteed-distinct colors to all concurrent active routes in stable earliest-runId order
  // so an already-running dog never changes color when a newer dog joins.
  const orderedGroups = Array.from(routeGroups.values()).sort((a, b) => a.firstRunId - b.firstRunId);
  const usedColors = new Set<string>();
  const colorByRouteKey = new Map<string, string>();
  for (const group of orderedGroups) {
    const color =
      group.preferredColor && !usedColors.has(group.preferredColor)
        ? group.preferredColor
        : pickRoutePaletteColor(group.routeKey, usedColors);
    usedColors.add(color);
    colorByRouteKey.set(group.routeKey, color);
  }

  // Build wire specs for all distinct active routes and lay them out with staggered parallel tracks
  const specs: WireLayoutSpec[] = [];
  for (const group of orderedGroups) {
    const color = colorByRouteKey.get(group.routeKey) ?? STAGE_ROUTE_PALETTE[0];
    for (let i = 0; i < group.stationIds.length - 1; i += 1) {
      const fromId = group.stationIds[i];
      const toId = group.stationIds[i + 1];
      const edgeKey = group.edgeKeys[i];
      const fromCard = cardById.get(fromId);
      const toCard = cardById.get(toId);
      if (!fromCard || !toCard) continue;
      const baseCorridor =
        fromCard.column === 'app'
          ? 'app->rule'
          : fromCard.column === 'rule' && toCard.column === 'relay'
            ? 'rule->relay'
            : fromCard.column === 'relay' && toCard.column === 'node'
              ? 'relay->node'
              : 'rule->node';
      const corridor = group.bandRuleId ? `${group.bandRuleId}:${baseCorridor}` : baseCorridor;
      const corridorKind: 'fan-in' | 'fan-out' = fromCard.column === 'app' ? 'fan-in' : 'fan-out';
      const kind: StageWire['kind'] =
        fromCard.column === 'app'
          ? 'active-app'
          : toCard.column === 'relay'
            ? 'active-relay'
            : 'active-node';
      const pathKey = `${group.routeKey}::${edgeKey}`;
      specs.push({
        key: pathKey,
        edgeKey,
        fromId,
        toId,
        corridor,
        corridorKind,
        orderHint: group.originY * 1000 + group.destY,
        color,
        routeKey: group.routeKey,
        kind,
        active: true,
        orderIndex: i,
        flowCount: group.runIds.length,
        bandRuleId: group.bandRuleId,
      });
    }
  }

  const laid = layoutWireSpecs(specs, cardById);

  const routeWiresByKey = new Map<string, { wires: StageWire[]; pathKeys: string[]; segments: CubicSegment[] }>();
  for (const group of orderedGroups) {
    const color = colorByRouteKey.get(group.routeKey) ?? STAGE_ROUTE_PALETTE[0];
    const rWires: StageWire[] = [];
    const rPathKeys: string[] = [];
    const rSegments: CubicSegment[] = [];
    for (let i = 0; i < group.edgeKeys.length; i += 1) {
      const edgeKey = group.edgeKeys[i];
      const pathKey = `${group.routeKey}::${edgeKey}`;
      const w = laid.get(pathKey);
      if (!w) continue;
      rWires.push(w);
      rPathKeys.push(pathKey);
      rSegments.push(w.segment);
      activeEdgeKeys.add(edgeKey);
      wires.push({
        pathKey,
        edgeKey,
        routeKey: group.routeKey,
        color,
        wire: w,
        runIds: [...group.runIds],
      });
    }
    if (rWires.length === group.edgeKeys.length) {
      routeWiresByKey.set(group.routeKey, { wires: rWires, pathKeys: rPathKeys, segments: rSegments });
    }
  }

  for (const item of resolvedPerRun) {
    const resolved = routeWiresByKey.get(item.routeKey);
    if (!resolved) continue;
    const color = colorByRouteKey.get(item.routeKey) ?? STAGE_ROUTE_PALETTE[0];
    byRunId.set(item.run.runId, {
      runId: item.run.runId,
      flowId: item.run.flowId,
      routeKey: item.routeKey,
      color,
      stationIds: item.stationIds,
      edgeKeys: item.edgeKeys,
      pathKeys: resolved.pathKeys,
      wires: resolved.wires,
      segments: resolved.segments,
    });
  }

  return { byRunId, wires, activeEdgeKeys };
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
