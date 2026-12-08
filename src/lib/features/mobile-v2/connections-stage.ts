import type { MobileConnectionItem } from './demo-data';
import type { CubicSegment } from './dog-kinematics';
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
  requiredId: string | null,
): AggregatedEntry[] {
  const sorted = Array.from(map.values()).sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    if (b.count !== a.count) return b.count - a.count;
    return a.label.localeCompare(b.label);
  });
  const top = sorted.slice(0, limit);
  if (requiredId && !top.some((item) => item.id === requiredId)) {
    const req = map.get(requiredId);
    if (req) {
      if (top.length >= limit) {
        top[top.length - 1] = req;
      } else {
        top.push(req);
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

  // Pick active highlighted connection (respecting focus if valid, else highest activity non-direct first)
  const sortedFlows = [...enriched].sort((a, b) => {
    if (a.hops.isDirect !== b.hops.isDirect) return a.hops.isDirect ? 1 : -1;
    if (isChainedLayout && a.hops.isChained !== b.hops.isChained) {
      return a.hops.isChained ? -1 : 1;
    }
    if (b.score !== a.score) return b.score - a.score;
    return b.conn.durationSec - a.conn.durationSec;
  });

  let activeFlow = sortedFlows[0];
  if (focus) {
    const matched = sortedFlows.find((item) => {
      if (focus.column === 'app') return item.app.groupKey === focus.id;
      if (focus.column === 'rule') return item.ruleId === focus.id;
      if (focus.column === 'relay') return item.relayId === focus.id;
      return item.nodeId === focus.id;
    });
    if (matched) activeFlow = matched;
  }

  const topApps = pickTopWithRequired(appMap, 4, activeFlow.app.groupKey);
  const topRules = pickTopWithRequired(ruleMap, 3, activeFlow.ruleId);
  const topRelays = isChainedLayout
    ? pickTopWithRequired(relayMap, 3, activeFlow.relayId)
    : [];
  const topNodes = pickTopWithRequired(nodeMap, 4, activeFlow.nodeId);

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
    appW = Math.round(123 * scale);
    ruleX = Math.round(162 * scale);
    ruleW = Math.round(64 * scale);
    nodeW = Math.round((hasStaticExit ? 112 : 102) * scale);
    nodeX = width - 4 - nodeW;
    columnCaptions = [
      { label: '应用', left: appX, width: appW },
      { label: '规则', left: ruleX, width: ruleW },
      { label: hasStaticExit ? '出口' : '节点', left: nodeX, width: nodeW },
    ];
  } else {
    appX = 3;
    appW = Math.round(125 * scale);
    ruleX = Math.round(149 * scale);
    ruleW = Math.round(62 * scale);
    relayX = Math.round(232 * scale);
    relayW = Math.round(50 * scale);
    nodeW = Math.round(74 * scale);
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
      active: entry.id === activeFlow.app.groupKey,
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
      active: entry.id === activeFlow.ruleId,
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
      active: entry.id === activeFlow.relayId,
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
      active: entry.id === activeFlow.nodeId,
    };
  });

  const appById = new Map(apps.map((c) => [c.id, c]));
  const ruleById = new Map(rules.map((c) => [c.id, c]));
  const relayById = new Map(relays.map((c) => [c.id, c]));
  const nodeById = new Map(nodes.map((c) => [c.id, c]));

  const inactiveWireMap = new Map<string, StageWire>();
  const activeWires: StageWire[] = [];
  const activeSegments: CubicSegment[] = [];
  const activeStationIds: string[] = [];

  // Build active wire path
  const activeAppCard = appById.get(activeFlow.app.groupKey);
  const activeRuleCard = ruleById.get(activeFlow.ruleId);
  const activeRelayCard = activeFlow.relayId ? relayById.get(activeFlow.relayId) : undefined;
  const activeNodeCard = nodeById.get(activeFlow.nodeId);

  const activeEdgeKeys = new Set<string>();

  if (activeAppCard && activeRuleCard) {
    activeStationIds.push(activeAppCard.id, activeRuleCard.id);
    const ruleJoinY = activeRuleCard.centerY - 1;
    const w1 = makeCubicPath(
      activeAppCard.x + activeAppCard.width - 1,
      activeAppCard.centerY,
      activeRuleCard.x + 1,
      ruleJoinY,
      0.38,
    );
    activeEdgeKeys.add(`${activeAppCard.id}->${activeRuleCard.id}`);
    activeWires.push({
      id: `active-1`,
      d: w1.d,
      segment: w1.segment,
      kind: 'active-app',
      active: true,
      orderIndex: 0,
    });
    activeSegments.push(w1.segment);

    if (isChainedLayout && activeFlow.hops.isChained && activeRelayCard && activeNodeCard) {
      activeStationIds.push(activeRelayCard.id, activeNodeCard.id);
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
      activeEdgeKeys.add(`${activeRuleCard.id}->${activeRelayCard.id}`);
      activeEdgeKeys.add(`${activeRelayCard.id}->${activeNodeCard.id}`);
      activeWires.push(
        {
          id: `active-2`,
          d: w2.d,
          segment: w2.segment,
          kind: 'active-relay',
          active: true,
          orderIndex: 1,
        },
        {
          id: `active-3`,
          d: w3.d,
          segment: w3.segment,
          kind: 'active-node',
          active: true,
          orderIndex: 2,
        },
      );
      activeSegments.push(w2.segment, w3.segment);
    } else if (activeNodeCard) {
      activeStationIds.push(activeNodeCard.id);
      const w2 = makeCubicPath(
        activeRuleCard.x + activeRuleCard.width - 1,
        ruleJoinY,
        activeNodeCard.x + 1,
        activeNodeCard.centerY,
        0.38,
      );
      activeEdgeKeys.add(`${activeRuleCard.id}->${activeNodeCard.id}`);
      activeWires.push({
        id: `active-2`,
        d: w2.d,
        segment: w2.segment,
        kind: 'active-node',
        active: true,
        orderIndex: 1,
      });
      activeSegments.push(w2.segment);
    }
  }

  // Build inactive wires from all real flows represented on stage
  for (const item of enriched) {
    const aCard = appById.get(item.app.groupKey);
    const rCard = ruleById.get(item.ruleId);
    const mCard = item.hops.isChained && item.relayId ? relayById.get(item.relayId) : undefined;
    const nCard = nodeById.get(item.nodeId);

    if (aCard && rCard) {
      const key = `${aCard.id}->${rCard.id}`;
      if (!activeEdgeKeys.has(key) && !inactiveWireMap.has(key)) {
        const targetY = rCard.active ? rCard.centerY + 7 : rCard.centerY;
        const wire = makeCubicPath(aCard.x + aCard.width - 1, aCard.centerY, rCard.x + 1, targetY, 0.5);
        inactiveWireMap.set(key, {
          id: key,
          d: wire.d,
          segment: wire.segment,
          kind: rCard.active ? 'inactive-rose' : 'inactive-muted',
          active: false,
        });
      }
    }

    if (isChainedLayout && item.hops.isChained && rCard && mCard) {
      const key = `${rCard.id}->${mCard.id}`;
      if (!activeEdgeKeys.has(key) && !inactiveWireMap.has(key)) {
        const startY = rCard.active ? rCard.centerY + 7 : rCard.centerY;
        const wire = makeCubicPath(rCard.x + rCard.width - 1, startY, mCard.x + 1, mCard.centerY, 0.5);
        inactiveWireMap.set(key, {
          id: key,
          d: wire.d,
          segment: wire.segment,
          kind: !rCard.active ? 'inactive-strong' : 'inactive-muted',
          active: false,
        });
      }
      if (nCard) {
        const key2 = `${mCard.id}->${nCard.id}`;
        if (!activeEdgeKeys.has(key2) && !inactiveWireMap.has(key2)) {
          const targetY =
            nCard.active && mCard.centerY > nCard.centerY
              ? nCard.centerY + Math.min(14, nCard.height * 0.2)
              : nCard.centerY;
          const wire = makeCubicPath(mCard.x + mCard.width - 1, mCard.centerY, nCard.x + 1, targetY, 0.45);
          inactiveWireMap.set(key2, {
            id: key2,
            d: wire.d,
            segment: wire.segment,
            kind: 'inactive-strong',
            active: false,
          });
        }
      }
    } else if (rCard && nCard) {
      const key = `${rCard.id}->${nCard.id}`;
      if (!activeEdgeKeys.has(key) && !inactiveWireMap.has(key)) {
        const startY = rCard.active ? rCard.centerY + 7 : rCard.centerY;
        const targetY =
          !isChainedLayout && nCard.active && rCard.centerY > nCard.centerY
            ? nCard.centerY + Math.min(16, nCard.height * 0.22)
            : nCard.centerY;
        const wire = makeCubicPath(rCard.x + rCard.width - 1, startY, nCard.x + 1, targetY, 0.48);
        inactiveWireMap.set(key, {
          id: key,
          d: wire.d,
          segment: wire.segment,
          kind: !nCard.isDirect && !rCard.active ? 'inactive-strong' : 'inactive-muted',
          active: false,
        });
      }
    }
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
    inactiveWires: Array.from(inactiveWireMap.values()),
    activeWires,
    activeSegments,
    activeStationIds,
    activeFlowId: activeFlow.conn.flowId,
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
