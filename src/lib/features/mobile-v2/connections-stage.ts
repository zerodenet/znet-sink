import type { MobileConnectionItem } from './demo-data';
import type { CubicSegment } from './dog-kinematics';
import { cleanNodeDisplayName, extractNodeRegion } from '$lib/features/mobile-v2/helpers';
import type { NodeIconStyle } from './state.svelte';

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

export type ConnectionFilterMode = 'app' | 'rule' | 'node';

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
  count: number;
  iconId?: AppIconId | null;
  rawNodeName?: string;
  isDirect?: boolean;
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

export interface ConnectionDisplayGroup {
  id: string;
  label: string;
  count: number;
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

export function formatConnectionNodeLabel(raw: string, nodeIconStyle: NodeIconStyle): string {
  const trimmed = (raw || '').trim();
  const lower = trimmed.toLowerCase();
  if (!trimmed || lower === 'direct' || trimmed === '直连') return '直连';
  if (lower === 'reject' || lower === 'block' || trimmed === '拒绝') return '拒绝';
  if (nodeIconStyle === 'flag') return stripFlagEmojis(cleanNodeDisplayName(trimmed)) || trimmed;
  const stripped = stripFlagEmojis(cleanNodeDisplayName(trimmed));
  if (stripped) return stripped;
  return extractNodeRegion(trimmed).code || trimmed;
}

export function isDirectTag(raw: string): boolean {
  const trimmed = (raw || '').trim();
  const lower = trimmed.toLowerCase();
  return !trimmed || lower === 'direct' || trimmed === '直连';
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

const RELAY_CENTERS: Record<number, readonly number[]> = {
  1: [146],
  2: [96, 180],
  3: [74, 154, 234],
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

export function buildConnectionsStageModel(
  connections: readonly MobileConnectionItem[],
  options: {
    stageWidth?: number;
    nodeIconStyle?: NodeIconStyle;
    focus?: StageFocusTarget | null;
  } = {},
): ConnectionsStageModel {
  const width = Math.max(300, Math.round(options.stageWidth ?? 366));
  const height = 312;
  const nodeIconStyle = options.nodeIconStyle ?? 'letter';
  const focus = options.focus ?? null;

  if (connections.length === 0) {
    return {
      width,
      height,
      isChainedLayout: false,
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
    score: number;
  }

  const enriched: EnrichedFlow[] = connections.map((conn) => {
    const app = resolveConnectionAppIdentity(conn);
    const ruleLabel = formatStageRuleLabel(conn);
    const ruleId = `rule:${formatConnectionRuleLabel(conn)}`;
    const hops = resolveConnectionHops(conn);
    const relayLabel = hops.relayNode ? formatConnectionNodeLabel(hops.relayNode, nodeIconStyle) : null;
    const relayId = hops.relayNode ? `relay:${hops.relayNode}` : null;
    const nodeLabel = formatConnectionNodeLabel(hops.exitNode, nodeIconStyle);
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
      score: connectionActivityScore(conn),
    };
  });

  const isChainedLayout = enriched.some((item) => item.hops.isChained);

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
    } else {
      nodeMap.set(item.nodeId, {
        id: item.nodeId,
        label: item.nodeLabel,
        count: 1,
        score: item.score,
        rawNodeName: item.hops.exitNode,
        isDirect: item.hops.isDirect,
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
    if (b.score !== a.score) return b.score - a.score;
    return b.count - a.count;
  });

  const scale = width / 366;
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
    nodeW = Math.round(102 * scale);
    nodeX = width - 4 - nodeW;
    columnCaptions = [
      { label: '应用', left: appX, width: appW },
      { label: '规则', left: ruleX, width: ruleW },
      { label: '节点', left: nodeX, width: nodeW },
    ];
  } else {
    appX = 4;
    appW = Math.round(84 * scale);
    ruleX = Math.round(112 * scale);
    ruleW = Math.round(58 * scale);
    relayX = Math.round(196 * scale);
    relayW = Math.round(64 * scale);
    nodeW = Math.round(78 * scale);
    nodeX = width - 4 - nodeW;
    columnCaptions = [
      { label: '应用', left: appX, width: appW },
      { label: '规则', left: ruleX, width: ruleW },
      { label: '中转', left: relayX, width: relayW },
      { label: '落地', left: nodeX, width: nodeW },
    ];
  }

  const appCenters = getCenters(topApps.length, APP_CENTERS);
  const ruleCenters = getCenters(topRules.length, RULE_CENTERS);
  const relayCenters = getCenters(topRelays.length, RELAY_CENTERS);
  const nodeCenters = getCenters(topNodes.length, NODE_CENTERS);

  const appCardH = isChainedLayout ? 36 : 34;
  const ruleCardH = 62;
  const relayCardH = 62;
  const nodeCardH = isChainedLayout ? 62 : 54;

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
      secondaryLabel: '规则',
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
      secondaryLabel: '中转',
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

  const nodes: StageColumnCard[] = topNodes.map((entry, idx) => {
    const cy = nodeCenters[idx];
    const h = entry.isDirect && isChainedLayout ? 52 : nodeCardH;
    return {
      id: entry.id,
      column: 'node',
      label: entry.label,
      secondaryLabel: isChainedLayout ? (entry.isDirect ? '本地' : '落地') : undefined,
      count: entry.count,
      rawNodeName: entry.rawNodeName,
      isDirect: Boolean(entry.isDirect),
      sharePercent: Math.max(18, Math.round((entry.count / maxNodeCount) * 84)),
      x: nodeX,
      y: Math.round(cy - h / 2),
      width: nodeW,
      height: h,
      centerY: cy,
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

    if (isChainedLayout && activeRelayCard && activeNodeCard) {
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
    const mCard = item.relayId ? relayById.get(item.relayId) : undefined;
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

    if (isChainedLayout && rCard && mCard) {
      const key = `${rCard.id}->${mCard.id}`;
      if (!activeEdgeKeys.has(key) && !inactiveWireMap.has(key)) {
        const startY = rCard.active ? rCard.centerY + 7 : rCard.centerY;
        const wire = makeCubicPath(rCard.x + rCard.width - 1, startY, mCard.x + 1, mCard.centerY, 0.5);
        inactiveWireMap.set(key, {
          id: key,
          d: wire.d,
          segment: wire.segment,
          kind: 'inactive-muted',
          active: false,
        });
      }
      if (nCard) {
        const key2 = `${mCard.id}->${nCard.id}`;
        if (!activeEdgeKeys.has(key2) && !inactiveWireMap.has(key2)) {
          const wire = makeCubicPath(mCard.x + mCard.width - 1, mCard.centerY, nCard.x + 1, nCard.centerY, 0.5);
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
        const wire = makeCubicPath(rCard.x + rCard.width - 1, startY, nCard.x + 1, nCard.centerY, 0.5);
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

export function buildConnectionGroups(
  connections: readonly MobileConnectionItem[],
  filterMode: ConnectionFilterMode,
  nodeIconStyle: NodeIconStyle = 'letter',
): ConnectionDisplayGroup[] {
  const map = new Map<string, { id: string; label: string; score: number; items: MobileConnectionItem[] }>();

  for (const conn of connections) {
    let key: string;
    let label: string;
    if (filterMode === 'rule') {
      label = formatConnectionRuleLabel(conn);
      key = `rule:${label}`;
    } else if (filterMode === 'node') {
      const hops = resolveConnectionHops(conn);
      label = hops.hops.map((hop) => formatConnectionNodeLabel(hop, nodeIconStyle)).join(' → ');
      key = `node:${hops.hops.join('>')}`;
    } else {
      const identity = resolveConnectionAppIdentity(conn);
      key = identity.groupKey;
      label = identity.stageLabel;
    }

    const score = connectionActivityScore(conn);
    const existing = map.get(key);
    if (existing) {
      existing.items.push(conn);
      existing.score += score;
    } else {
      map.set(key, { id: key, label, score, items: [conn] });
    }
  }

  return Array.from(map.values())
    .sort((a, b) => {
      if (b.score !== a.score) return b.score - a.score;
      if (b.items.length !== a.items.length) return b.items.length - a.items.length;
      return a.label.localeCompare(b.label);
    })
    .map((group) => ({
      id: group.id,
      label: group.label,
      count: group.items.length,
      items: [...group.items].sort((a, b) => connectionActivityScore(b) - connectionActivityScore(a)),
    }));
}
