import appPackage from '../../../../package.json' with { type: 'json' };
import { subscriptionUsage } from '../mobile/subscription-usage';
import { parseNodeName } from '$lib/services/node-utils';
import type { ClientScope, PolicyGroup, ProbeObservation } from '$lib/types/gui-api';

export type RegionCode = 'HK' | 'JP' | 'US' | 'SG' | 'KR' | 'DE' | 'GB' | 'TW' | 'FR' | 'NL' | 'CA' | 'AU' | 'IN';

export interface NodeRegionInfo {
  code: string | null;
  flagCode: string | null;
  badgeClass: string;
}

const REGION_MATCHERS: Array<{ code: RegionCode; flag: string; badgeClass: string; pattern: RegExp }> = [
  { code: 'HK', flag: 'hk', badgeClass: 'm-cc-hk', pattern: /香港|\bHK\b|hong\s*kong/i },
  { code: 'JP', flag: 'jp', badgeClass: 'm-cc-jp', pattern: /日本|东京|大阪|\bJP\b|japan|tokyo|osaka/i },
  { code: 'US', flag: 'us', badgeClass: 'm-cc-us', pattern: /美国|洛杉矶|硅谷|圣何塞|西雅图|纽约|\bUS\b|united\s*states|america/i },
  { code: 'SG', flag: 'sg', badgeClass: 'm-cc-sg', pattern: /新加坡|狮城|\bSG\b|singapore/i },
  { code: 'KR', flag: 'kr', badgeClass: 'm-cc-kr', pattern: /韩国|首尔|\bKR\b|korea|seoul/i },
  { code: 'DE', flag: 'de', badgeClass: 'm-cc-de', pattern: /德国|法兰克福|\bDE\b|germany|frankfurt/i },
  { code: 'GB', flag: 'gb', badgeClass: 'm-cc-gb', pattern: /英国|伦敦|\bUK\b|\bGB\b|britain|london/i },
  { code: 'TW', flag: 'tw', badgeClass: 'm-cc-tw', pattern: /台湾|台北|\bTW\b|taiwan|taipei/i },
  { code: 'IN', flag: 'in', badgeClass: 'm-cc-sg', pattern: /印度|孟买|班加罗尔|\bIN\b|india|mumbai/i },
  { code: 'FR', flag: 'fr', badgeClass: 'm-cc-us', pattern: /法国|巴黎|\bFR\b|france|paris/i },
  { code: 'NL', flag: 'nl', badgeClass: 'm-cc-de', pattern: /荷兰|阿姆斯特丹|\bNL\b|netherlands/i },
  { code: 'CA', flag: 'ca', badgeClass: 'm-cc-hk', pattern: /加拿大|多伦多|\bCA\b|canada/i },
  { code: 'AU', flag: 'au', badgeClass: 'm-cc-gb', pattern: /澳大利亚|悉尼|\bAU\b|australia/i },
];

export const ZH_CN_COLLATOR = new Intl.Collator('zh-CN');
export const EN_BASE_COLLATOR = new Intl.Collator('en', { sensitivity: 'base' });

const nodeRegionCache = new Map<string, NodeRegionInfo>();
const cleanNodeNameCache = new Map<string, string>();
const HELPER_CACHE_LIMIT = 512;

function cacheBounded<V>(map: Map<string, V>, key: string, value: V): V {
  if (map.size >= HELPER_CACHE_LIMIT) {
    const oldest = map.keys().next().value;
    if (oldest !== undefined) map.delete(oldest);
  }
  map.set(key, value);
  return value;
}

export function extractNodeRegion(name: string): NodeRegionInfo {
  const cached = nodeRegionCache.get(name);
  if (cached) return cached;
  const parsed = parseNodeName(name);
  if (parsed.flagCode) {
    const upper = parsed.flagCode.toUpperCase();
    const byFlag = REGION_MATCHERS.find((item) => item.code === upper);
    if (byFlag) {
      return cacheBounded(nodeRegionCache, name, {
        code: byFlag.code,
        flagCode: byFlag.flag,
        badgeClass: byFlag.badgeClass,
      });
    }
  }
  for (const item of REGION_MATCHERS) {
    if (item.pattern.test(name)) {
      return cacheBounded(nodeRegionCache, name, {
        code: item.code,
        flagCode: item.flag,
        badgeClass: item.badgeClass,
      });
    }
  }
  if (parsed.flagCode) {
    return cacheBounded(nodeRegionCache, name, {
      code: parsed.flagCode.toUpperCase(),
      flagCode: parsed.flagCode.toLowerCase(),
      badgeClass: 'm-cc-default',
    });
  }
  return cacheBounded(nodeRegionCache, name, {
    code: null,
    flagCode: null,
    badgeClass: 'm-cc-default',
  });
}

export function cleanNodeDisplayName(name: string): string {
  const cached = cleanNodeNameCache.get(name);
  if (cached !== undefined) return cached;
  const parsed = parseNodeName(name);
  return cacheBounded(cleanNodeNameCache, name, parsed.cleanName || name);
}

/**
 * Format protocol + transport/security label strictly following Zero UI v2 rules:
 * - Never expose server host/IP or port.
 * - Never show unsupported AnyTLS / TUIC labels or residential/F/Q tags.
 */
export function formatProtocolSummary(protocol?: string, transport?: string, security?: string): string {
  const rawProto = (protocol ?? '').trim().toLowerCase();
  let main = 'VLESS';
  if (rawProto.includes('vless')) main = 'VLESS';
  else if (rawProto.includes('hysteria2') || rawProto.includes('hy2')) main = 'Hysteria2';
  else if (rawProto.includes('trojan')) main = 'Trojan';
  else if (rawProto.includes('vmess')) main = 'VMess';
  else if (rawProto === 'ss' || rawProto.includes('shadowsocks')) main = 'SS';
  else if (rawProto.includes('mieru')) main = 'mieru';
  else if (rawProto.includes('wireguard') || rawProto === 'wg') main = 'WireGuard';
  else if (rawProto.includes('direct')) main = 'DIRECT';
  else if (rawProto.includes('reject') || rawProto.includes('block')) main = 'REJECT';
  else if (rawProto) main = protocol!.trim().toUpperCase();

  const detail = (security || transport || '').trim();
  if (!detail) return main;
  const upperDetail = detail.toLowerCase() === 'reality'
    ? 'REALITY'
    : detail.toUpperCase();
  if (upperDetail === main.toUpperCase()) return main;
  return `${main} · ${upperDetail}`;
}

export type LatencyTone = 'ok' | 'mid' | 'slow' | 'bad';
export type NodeProbeErrorKind = 'timeout' | 'unreachable' | 'failed';

export function classifyProbeFailure(message?: string | null): NodeProbeErrorKind {
  const raw = (message ?? '').trim();
  if (!raw) return 'unreachable';
  const lower = raw.toLowerCase();
  if (lower.includes('超时') || /timed?\s*out|deadline/.test(lower)) {
    return 'timeout';
  }
  if (
    /not[\s_]*running|core_not_running|connection_closed/.test(lower) ||
    lower.includes('未启动') ||
    lower.includes('未运行') ||
    lower.includes('请先开启代理连接')
  ) {
    return 'failed';
  }
  if (
    /not\s*found|invalid|unsupported|ipc|api_error|denied|forbidden|rejected/.test(lower) &&
    !/connect|handshake|tls|refused|reset|eof|unreachable|dns|network/.test(lower)
  ) {
    return 'failed';
  }
  return 'unreachable';
}

export function latencyTone(ms?: number | null, alive?: boolean): LatencyTone {
  if (alive === false || (typeof ms === 'number' && ms < 0)) return 'bad';
  if (typeof ms !== 'number' || !Number.isFinite(ms) || ms <= 0) return 'bad';
  if (ms < 500) return 'ok';
  if (ms <= 1000) return 'mid';
  return 'slow';
}

export function formatLatencyText(
  ms?: number | null,
  alive?: boolean,
  errorKind?: NodeProbeErrorKind | null,
): string {
  if (alive === false || (typeof ms === 'number' && ms < 0)) {
    if (errorKind === 'failed') return '失败';
    return '超时';
  }
  if (typeof ms !== 'number' || !Number.isFinite(ms) || ms <= 0) return '—';
  return `${Math.round(ms)}ms`;
}

export interface NodeProbeVisibilityState {
  delayMs?: number | null;
  alive?: boolean;
  probeErrorKind?: NodeProbeErrorKind | null;
}

/**
 * A node only counts as timed out / failed when the last probe explicitly failed.
 * Nodes that were never probed (no latency result) stay visible.
 */
export function isNodeProbeTimedOut(node: NodeProbeVisibilityState): boolean {
  if (
    node.probeErrorKind === 'timeout' ||
    node.probeErrorKind === 'unreachable' ||
    node.probeErrorKind === 'failed'
  ) {
    return true;
  }
  return typeof node.delayMs === 'number' && Number.isFinite(node.delayMs) && node.delayMs < 0;
}

/** Display-only filter: never mutates probe sources, so hidden nodes still get probed. */
export function filterVisibleNodes<T extends NodeProbeVisibilityState & { tag: string }>(
  nodes: readonly T[],
  options: { autoHideTimeoutNodes: boolean; keepTags?: ReadonlySet<string> },
): T[] {
  if (!options.autoHideTimeoutNodes) return [...nodes];
  return nodes.filter(
    (node) => options.keepTags?.has(node.tag) || !isNodeProbeTimedOut(node),
  );
}

/** Keep non-node members (subgroups, built-ins) unless the member itself is a hidden node. */
export function filterGroupMemberTags(
  members: readonly string[],
  hiddenNodeTags: ReadonlySet<string>,
): string[] {
  if (hiddenNodeTags.size === 0) return [...members];
  const seen = new Set<string>();
  const visible: string[] = [];
  for (const tag of members) {
    if (!tag || seen.has(tag)) continue;
    seen.add(tag);
    if (hiddenNodeTags.has(tag)) continue;
    visible.push(tag);
  }
  return visible;
}

export interface SplitRate {
  value: string;
  unit: string;
}

export function splitMobileRate(bytesPerSec: number): SplitRate {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) {
    return { value: '0.00', unit: 'MB/s' };
  }
  if (bytesPerSec >= 1_000_000_000) {
    return { value: (bytesPerSec / 1_000_000_000).toFixed(2), unit: 'GB/s' };
  }
  if (bytesPerSec >= 1_000_000) {
    return { value: (bytesPerSec / 1_000_000).toFixed(2), unit: 'MB/s' };
  }
  if (bytesPerSec >= 1_000) {
    return { value: (bytesPerSec / 1_000).toFixed(1), unit: 'KB/s' };
  }
  return { value: String(Math.round(bytesPerSec)), unit: 'B/s' };
}

export function formatMobileBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(2)} GB`;
  if (bytes >= 1_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`;
  if (bytes >= 1_000) return `${Math.round(bytes / 1_000)} KB`;
  return `${Math.round(bytes)} B`;
}

export function formatMobileBytesSplit(bytes: number): SplitRate {
  if (!Number.isFinite(bytes) || bytes <= 0) return { value: '0.00', unit: 'GB' };
  if (bytes >= 1_000_000_000) return { value: (bytes / 1_000_000_000).toFixed(2), unit: 'GB' };
  if (bytes >= 1_000_000) return { value: (bytes / 1_000_000).toFixed(2), unit: 'MB' };
  if (bytes >= 1_000) return { value: (bytes / 1_000).toFixed(1), unit: 'KB' };
  return { value: String(Math.round(bytes)), unit: 'B' };
}

export function formatUptime(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(safe / 3600);
  const m = Math.floor((safe % 3600) / 60);
  const s = safe % 60;
  return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

export function formatFlowDuration(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds));
  const m = Math.floor(safe / 60);
  const s = safe % 60;
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

export function formatRelativeTime(timestampMs?: number | null): string {
  if (!timestampMs || !Number.isFinite(timestampMs)) return '未知时间';
  const diffSec = Math.max(0, Math.floor((Date.now() - timestampMs) / 1000));
  if (diffSec < 60) return '刚刚';
  const min = Math.floor(diffSec / 60);
  if (min < 60) return `${min} 分钟前`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr} 小时前`;
  const days = Math.floor(hr / 24);
  if (days === 1) return '昨天';
  return `${days} 天前`;
}

export function formatRelativeUpdated(timestampMs?: number | null): string {
  if (!timestampMs || !Number.isFinite(timestampMs)) return '未更新';
  const diffSec = Math.max(0, Math.floor((Date.now() - timestampMs) / 1000));
  if (diffSec < 60) return '刚刚更新';
  const min = Math.floor(diffSec / 60);
  if (min < 60) return `${min} 分钟前更新`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr} 小时前更新`;
  const days = Math.floor(hr / 24);
  if (days === 1) return '昨天更新';
  return `${days} 天前更新`;
}

export function canRefreshProfileSubscription(
  profile: { kind: 'subscription' | 'local' } | null | undefined,
): boolean {
  return profile?.kind === 'subscription';
}

export function formatProfileTimestamp(profile: {
  kind: 'subscription' | 'local';
  updatedAtMs?: number | null;
  lastSyncAtMs?: number | null;
}): string {
  if (profile.kind === 'subscription') {
    const syncAtMs = profile.lastSyncAtMs;
    if (!syncAtMs || !Number.isFinite(syncAtMs)) return '未同步';
    const base = formatRelativeUpdated(syncAtMs);
    if (base === '未更新') return '未同步';
    return base.replace(/更新$/, '同步');
  }
  const base = formatRelativeUpdated(profile.updatedAtMs);
  if (base === '未更新') return '本地配置';
  return base.replace(/更新$/, '保存');
}

export function formatLocalProfileImportTime(timestampMs?: number | null): string {
  if (!timestampMs || !Number.isFinite(timestampMs)) return '本地导入';
  const d = new Date(timestampMs);
  if (Number.isNaN(d.getTime())) return '本地导入';
  const minutes = String(d.getMinutes()).padStart(2, '0');
  return `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()} ${d.getHours()}:${minutes}`;
}

export const MAX_PROFILE_NAME_LENGTH = 32;

export interface SubscriptionUserAgentPreset {
  value: string;
  label: string;
  description: string;
}

export const DEFAULT_SUBSCRIPTION_USER_AGENT_HINT = '首次使用 Zero，必要时依次尝试组合标识和独立客户端；刷新优先沿用成功身份';

export const SUBSCRIPTION_USER_AGENT_PRESETS: readonly SubscriptionUserAgentPreset[] = [
  {
    value: '',
    label: '自动（首次优先 ZNet-Sink）',
    description: DEFAULT_SUBSCRIPTION_USER_AGENT_HINT,
  },
  { value: 'Clash.Meta', label: 'Clash Meta / Mihomo', description: 'Clash.Meta' },
  { value: 'mihomo/1.19.28', label: 'Mihomo (1.19)', description: 'mihomo/1.19.28' },
  { value: 'clash-verge/v2.2.3', label: 'Clash Verge', description: 'clash-verge/v2.2.3' },
  { value: 'sing-box/1.11.0', label: 'sing-box', description: 'sing-box/1.11.0' },
  { value: 'v2rayN/7.0', label: 'v2rayN', description: 'v2rayN/7.0' },
  { value: 'Shadowrocket/2099', label: 'Shadowrocket', description: 'Shadowrocket/2099' },
  { value: 'Surge/5', label: 'Surge', description: 'Surge/5' },
  { value: 'Zero/0.0.3', label: 'Zero', description: 'Zero/0.0.3' },
];

export function isSubscriptionUserAgentPreset(value: string | null | undefined): boolean {
  const trimmed = (value ?? '').trim();
  return SUBSCRIPTION_USER_AGENT_PRESETS.some((item) => item.value === trimmed);
}


export function formatSubscriptionUserAgentLabel(
  value: string | null | undefined,
  format: import('$lib/types/domain').SubscriptionFormat = 'auto',
  cachedAgent?: string,
): string {
  const trimmed = (value ?? '').trim();
  if (!trimmed) {
    const client = 'ZNet-Sink/' + appPackage.version;
    if (format !== 'auto') return '固定 · ' + (format === 'clash-yaml' ? 'Clash.Meta' : client);
    if (cachedAgent === client + ' (Android; Clash.Meta; mihomo; sing-box)') return '刷新优先 · Zero 组合兼容';
    // Only negotiated presets can be reused; the explicit Zero preset isn't
    // the host's versioned default. Never display arbitrary cached strings.
    const known = cachedAgent === client || (cachedAgent && cachedAgent !== 'Zero/0.0.3' &&
      SUBSCRIPTION_USER_AGENT_PRESETS.some(p => p.value === cachedAgent));
    return known ? '刷新优先 · ' + cachedAgent : '首次 · ' + client;
  }
  const preset = SUBSCRIPTION_USER_AGENT_PRESETS.find((item) => item.value === trimmed);
  return preset ? `${preset.label}（${preset.value}）` : trimmed;
}

export function clampProfileName(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  const chars = Array.from(trimmed);
  return chars.length > MAX_PROFILE_NAME_LENGTH
    ? chars.slice(0, MAX_PROFILE_NAME_LENGTH).join('')
    : trimmed;
}

const profileNameSegments = new Intl.Segmenter(undefined, { granularity: 'grapheme' });

export function profileInitial(name: string): string {
  return profileNameSegments.segment(name.trim()).containing(0)?.segment ?? '?';
}

export interface SubscriptionTrafficSource {
  usedBytes?: number | null;
  kind?: 'subscription' | 'local';
  uploadBytes?: number | null;
  downloadBytes?: number | null;
  totalBytes?: number | null;
  expireAtUnixMs?: number | null;
}

export interface SubscriptionTrafficDisplay {
  invalid: boolean;
  usedBytes: number | null;
  totalBytes: number | null;
  uploadBytes: number | null;
  downloadBytes: number | null;
  percent: number | null;
  clampedPercent: number | null;
  tone: 'normal' | 'warn' | 'danger';
  barColorClass: string;
  usageLabel: string;
  expireLabel: string | null;
  usedText: string | null;
  totalText: string | null;
  uploadText: string | null;
  downloadText: string | null;
}

export function formatSubscriptionTraffic(
  profile: SubscriptionTrafficSource | null | undefined,
): SubscriptionTrafficDisplay | null {
  if (!profile || profile.kind === 'local') return null;

  const { upload: uploadBytes, download: downloadBytes, used: usedBytes, total: totalBytes, invalid } = subscriptionUsage(profile);

  const hasAnyTrafficField =
    usedBytes !== null || totalBytes !== null || uploadBytes !== null || downloadBytes !== null;
  if (!hasAnyTrafficField && !invalid) {
    return null;
  }

  const rawPercent =
    usedBytes !== null && totalBytes !== null && totalBytes > 0
      ? (usedBytes / totalBytes) * 100
      : null;
  const percent = rawPercent !== null ? Math.round(rawPercent * 10) / 10 : null;
  const clampedPercent =
    rawPercent !== null ? Math.max(0, Math.min(100, rawPercent)) : null;

  const tone: 'normal' | 'warn' | 'danger' =
    rawPercent !== null && rawPercent > 90
      ? 'danger'
      : rawPercent !== null && rawPercent >= 70
        ? 'warn'
        : 'normal';

  const barColorClass =
    tone === 'danger'
      ? 'bg-m-red'
      : tone === 'warn'
        ? 'bg-m-amber'
        : 'bg-m-blue';

  const usedText = usedBytes !== null ? formatMobileBytes(usedBytes) : null;
  const totalText = totalBytes !== null ? formatMobileBytes(totalBytes) : null;
  const usageLabel =
    usedText !== null && totalText !== null
      ? `${usedText} / ${totalText}`
      : usedText !== null
        ? `已用 ${usedText}`
        : totalText !== null
          ? `用量未知 / ${totalText}`
          : '用量未知';

  let expireLabel: string | null = null;
  if (
    typeof profile.expireAtUnixMs === 'number' &&
    Number.isFinite(profile.expireAtUnixMs) &&
    profile.expireAtUnixMs > 0
  ) {
    const d = new Date(profile.expireAtUnixMs);
    if (!Number.isNaN(d.getTime())) {
      expireLabel = `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()}`;
    }
  }

  return {
    invalid,
    usedBytes,
    totalBytes,
    uploadBytes,
    downloadBytes,
    percent,
    clampedPercent,
    tone,
    barColorClass,
    usageLabel,
    expireLabel,
    usedText,
    totalText,
    uploadText: uploadBytes !== null ? formatMobileBytes(uploadBytes) : null,
    downloadText: downloadBytes !== null ? formatMobileBytes(downloadBytes) : null,
  };
}

export function formatGroupKindLabel(kind: 'URLTEST' | 'SELECTOR' | 'FALLBACK' | 'LOADBALANCE' | string): string {
  const upper = (kind || '').trim().toUpperCase();
  if (upper === 'URLTEST' || upper === 'URL-TEST' || upper === 'URL_TEST') return '自动测速';
  if (upper === 'FALLBACK') return '故障转移';
  if (upper === 'LOADBALANCE' || upper === 'LOAD-BALANCE' || upper === 'LOAD_BALANCE') return '负载均衡';
  return '手动选择';
}

const GENERIC_SUBSCRIPTION_PATH_SEGMENTS = new Set([
  'sub',
  'subs',
  'subscribe',
  'subscription',
  'subscriptions',
  'link',
  'links',
  'download',
  'api',
  'config',
  'configs',
  'clash',
  'v2ray',
  'singbox',
  'sing-box',
  'zero',
  'get',
  'fetch',
  'client',
  'profile',
  'profiles',
  'node',
  'nodes',
  'proxy',
  'proxies',
  'v1',
  'v2',
  'v3',
  'index',
  'default',
  'raw',
]);

function isOpaqueSubscriptionToken(segment: string): boolean {
  if (/^\d+$/.test(segment)) return true;
  if (/^[0-9a-f]{12,}$/i.test(segment)) return true;
  if (/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(segment)) return true;
  if (segment.length >= 16 && /^[A-Za-z0-9_-]+$/.test(segment)) {
    const hasLower = /[a-z]/.test(segment);
    const hasUpper = /[A-Z]/.test(segment);
    const hasDigit = /\d/.test(segment);
    const classCount = Number(hasLower) + Number(hasUpper) + Number(hasDigit);
    if (classCount >= 2) return true;
  }
  return false;
}

function safeDecodeSubscriptionSegment(raw: string): string {
  try {
    return decodeURIComponent(raw).trim();
  } catch {
    return raw.trim();
  }
}

export function deriveSubscriptionNameFromUrl(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return '';

    const hashRemark = safeDecodeSubscriptionSegment(parsed.hash.replace(/^#/, ''));
    if (
      hashRemark.length >= 1 &&
      hashRemark.length <= 80 &&
      !isOpaqueSubscriptionToken(hashRemark)
    ) {
      return clampProfileName(hashRemark);
    }

    for (const key of ['name', 'remarks', 'remark', 'title', 'filename', 'profile']) {
      const param = parsed.searchParams.get(key)?.trim();
      if (!param) continue;
      const cleaned = param.replace(/\.(yaml|yml|json|txt)$/i, '').trim();
      if (
        cleaned.length >= 1 &&
        cleaned.length <= 80 &&
        !GENERIC_SUBSCRIPTION_PATH_SEGMENTS.has(cleaned.toLowerCase()) &&
        !isOpaqueSubscriptionToken(cleaned)
      ) {
        return clampProfileName(cleaned);
      }
    }

    const tail = parsed.pathname.split('/').filter(Boolean).at(-1);
    if (tail) {
      const decoded = safeDecodeSubscriptionSegment(tail).replace(/\.(yaml|yml|json|txt)$/i, '').trim();
      if (
        decoded.length >= 2 &&
        decoded.length <= 80 &&
        !GENERIC_SUBSCRIPTION_PATH_SEGMENTS.has(decoded.toLowerCase()) &&
        !isOpaqueSubscriptionToken(decoded)
      ) {
        return clampProfileName(decoded);
      }
    }

    return clampProfileName(parsed.hostname.replace(/^www\./i, ''));
  } catch {
    return '';
  }
}

export function maskSubscriptionUrl(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  try {
    const url = new URL(trimmed);
    const segments = url.pathname.split('/').filter(Boolean);
    const prefix = segments.length > 0 ? `/${segments[0]}/••••` : '/••••';
    const keys = [...url.searchParams.keys()];
    const query = keys.length > 0 ? `?${keys[0]}=••••` : '';
    return `${url.origin}${prefix}${query}`;
  } catch {
    if (trimmed.length <= 20) return '••••••••';
    return `${trimmed.slice(0, 16)}••••${trimmed.slice(-4)}`;
  }
}

export interface SmoothChartPaths {
  line: string;
  area: string;
  lastX: number;
  lastY: number;
}

export function buildSmoothChartPaths(
  values: number[],
  width: number,
  height: number,
  maxOverride?: number,
  padTop = 10,
  padBottom = 10,
  minOverride = 0,
): SmoothChartPaths {
  const pts = values.length >= 2 ? values : [0, 0];
  const floor = Math.max(0, minOverride);
  const peak = Math.max(maxOverride ?? 0, ...pts, floor + 1);
  const span = Math.max(1, peak - floor);
  const usableH = Math.max(4, height - padTop - padBottom);
  const stepX = width / (pts.length - 1);

  const coords = pts.map((v, idx) => {
    const ratio = Math.max(0, Math.min(1, (v - floor) / span));
    return {
      x: idx * stepX,
      y: height - padBottom - ratio * usableH,
    };
  });

  let d = `M${coords[0].x.toFixed(1)},${coords[0].y.toFixed(1)}`;
  for (let i = 1; i < coords.length; i++) {
    const prev = coords[i - 1];
    const curr = coords[i];
    const midX = ((prev.x + curr.x) / 2).toFixed(1);
    d += ` C${midX},${prev.y.toFixed(1)} ${midX},${curr.y.toFixed(1)} ${curr.x.toFixed(1)},${curr.y.toFixed(1)}`;
  }

  const last = coords[coords.length - 1];
  const area = `${d} L${width.toFixed(1)},${height.toFixed(1)} L0,${height.toFixed(1)} Z`;
  return { line: d, area, lastX: last.x, lastY: last.y };
}

export interface RestoredProbeObservation {
  delayMs: number;
  alive: boolean;
  probeErrorKind: NodeProbeErrorKind | null;
  observedAtMs: number;
}

export function sameProbeConfiguration(a: ClientScope | null, b: ClientScope | null): boolean {
  return a?.profileId === b?.profileId && String(a?.configRevision) === String(b?.configRevision);
}

/** The host filters its observation store; reject any mismatched row at the projection boundary too. */
export function extractLatestProbeObservations(
  observations: readonly ProbeObservation[],
  scope: ClientScope,
): Map<string, RestoredProbeObservation> {
  const latest = new Map<string, RestoredProbeObservation>();
  for (const res of observations) {
    if (!scope.profileId || !sameProbeConfiguration(res.scope, scope) || !res.targetTag) continue;
    const observedAtMs = res.observedAtUnixMs;
    if (observedAtMs < (latest.get(res.targetTag)?.observedAtMs ?? 0)) continue;
    const latency = res.latencyMs;
    const success = res.reachable && typeof latency === 'number' && Number.isFinite(latency) && latency >= 0;
    latest.set(res.targetTag, {
      delayMs: success ? Math.round(latency) : -1,
      alive: success,
      probeErrorKind: success ? null : classifyProbeFailure(res.message),
      observedAtMs,
    });
  }
  return latest;
}

/**
 * Compute the latest probe timestamp for a policy group across itself and all nested members
 * (cycle-safe) from restored or live probe observations.
 */
export function computeGroupLastProbeAtMs(
  groupName: string,
  groups: ReadonlyArray<{ name: string; members: readonly string[] }>,
  observations: ReadonlyMap<string, RestoredProbeObservation>,
): number {
  const groupByName = new Map(groups.map((g) => [g.name, g]));
  const visitedGroups = new Set<string>();
  let latestMs = observations.get(groupName)?.observedAtMs ?? 0;

  const walk = (name: string) => {
    if (visitedGroups.has(name)) return;
    visitedGroups.add(name);
    const group = groupByName.get(name);
    if (!group) return;
    for (const member of group.members) {
      const obs = observations.get(member);
      if (obs && obs.observedAtMs > latestMs) {
        latestMs = obs.observedAtMs;
      }
      if (groupByName.has(member)) {
        walk(member);
      }
    }
  };

  walk(groupName);
  return latestMs;
}

export interface MobilePolicyGroupProjection {
  groups: PolicyGroup[];
  scope: ClientScope | null;
  runtimeConfirmed: boolean;
}

function sameClientScope(a?: ClientScope | null, b?: ClientScope | null): boolean {
  return !!a?.profileId && a.profileId === b?.profileId && a.coreInstanceId === b?.coreInstanceId
    && String(a.configRevision) === String(b.configRevision);
}

function normalizedPolicyGroupKind(kind?: string | null): string {
  const value = (kind ?? '').trim().toLowerCase();
  if (value === 'select' || value === 'selector') return 'selector';
  if (value === 'urltest' || value === 'url_test' || value === 'url-test') return 'url_test';
  if (value === 'loadbalance' || value === 'load_balance' || value === 'load-balance') return 'loadbalance';
  return value;
}

function samePolicyGroupSkeleton(a: PolicyGroup, b: PolicyGroup): boolean {
  return normalizedPolicyGroupKind(a.kind) === normalizedPolicyGroupKind(b.kind)
    && a.outbounds.length === b.outbounds.length
    && a.outbounds.every((member, index) => member.tag === b.outbounds[index]?.tag);
}

/**
 * Select the policy groups that may be projected for the active mobile profile.
 * Runtime groups are usable only when their scope and exact skeleton match the
 * active config. Otherwise the config skeleton is displayed without merging old
 * runtime members, and selection scope stays unconfirmed.
 */
export function resolveMobilePolicyGroupProjection(input: {
  activeProfileId: string | null;
  activeScope: ClientScope | null;
  runtimeGroupsError: boolean;
  livePolicyGroups: readonly PolicyGroup[];
  configPolicyGroups: readonly PolicyGroup[];
}): MobilePolicyGroupProjection {
  const live = [...input.livePolicyGroups];
  const config = [...input.configPolicyGroups];
  const activeScope = input.activeProfileId && input.activeScope?.profileId === input.activeProfileId
    ? input.activeScope
    : null;
  const configByName = new Map(config.map((group) => [group.name, group]));
  const runtimeConfirmed = live.length > 0
    && live.length === config.length
    && !input.runtimeGroupsError
    && activeScope != null
    && live.every((group) => {
      if (!sameClientScope(group.scope, activeScope)) return false;
      const skeleton = configByName.get(group.name);
      return Boolean(skeleton && samePolicyGroupSkeleton(group, skeleton));
    });

  if (runtimeConfirmed) {
    return { groups: live, scope: { ...activeScope! }, runtimeConfirmed: true };
  }

  if (live.length > 0) {
    // A runtime snapshot exists but cannot be bound to this active config.
    // Keep the config skeleton for display, but do not authorize selection.
    return { groups: config, scope: null, runtimeConfirmed: false };
  }

  if (!input.runtimeGroupsError && activeScope && config.length > 0) {
    const configScope = config[0]?.scope;
    if (configScope && configScope.profileId === input.activeProfileId
        && sameClientScope(configScope, activeScope)
        && config.every((group) => sameClientScope(group.scope, configScope))) {
      return { groups: config, scope: { ...activeScope }, runtimeConfirmed: false };
    }
  }
  return { groups: config, scope: null, runtimeConfirmed: false };
}

export interface MobileRulesHydrationState {
  loadState: 'idle' | 'loading' | 'ready' | 'error';
  loadError: string | null;
  owner: { profileId: string | null; revision: number | null } | null;
  activeProfileId: string | null;
  activeProfileRevision: number | null;
  projectionProfileId: string | null;
}

/** Rule counts are displayable only when they describe the active profile revision. */
export function isMobileRulesProjectionReady(input: MobileRulesHydrationState): boolean {
  return input.loadState === 'ready'
    && !input.loadError
    && input.owner != null
    && input.owner.profileId === input.activeProfileId
    && input.owner.revision === input.activeProfileRevision
    && input.projectionProfileId === input.activeProfileId;
}
