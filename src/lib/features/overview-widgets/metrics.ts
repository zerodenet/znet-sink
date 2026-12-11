import type { GuiConnectionItem, GuiDnsQueryRecord, PolicyGroup } from '$lib/types/gui-api';

export interface DistributionSlice {
  key: string;
  label: string;
  count: number;
  percent: number;
  color: string;
}

export interface DonutArc extends DistributionSlice {
  dashArray: string;
  dashOffset: number;
}

export interface TrafficRankItem {
  label: string;
  bytes: number;
  percent: number;
}

export interface NodeLatencySpreadItem {
  tag: string;
  delayMs: number;
  minMs: number;
  maxMs: number;
  alive: boolean;
}

export interface NodeLatencySpread {
  fastestMs: number | null;
  slowestMs: number | null;
  unreachableCount: number;
  scaleMaxMs: number;
  items: NodeLatencySpreadItem[];
}

// Calm, high-contrast categorical series aligned with `.engineering/ui-design.md`.
const OUTBOUND_PALETTE = [
  'var(--traffic-down, #087E8B)',
  '#4F65E5',
  'var(--traffic-up, #6553B8)',
  '#2E7D6B',
  '#7A869F',
];

function outboundBucketLabel(conn: GuiConnectionItem): string {
  const tag = conn.outboundTag?.trim();
  if (tag) return tag;
  const action = conn.routeAction?.trim().toLowerCase();
  if (action === 'direct') return 'direct';
  if (action === 'block' || action === 'reject') return 'block';
  return '未分类';
}

export function summarizeOutboundConnections(
  connections: readonly GuiConnectionItem[],
  maxCategories = 4,
): { total: number; slices: DistributionSlice[] } {
  const total = connections.length;
  if (total === 0) return { total: 0, slices: [] };

  const counts = new Map<string, number>();
  for (const conn of connections) {
    const label = outboundBucketLabel(conn);
    counts.set(label, (counts.get(label) ?? 0) + 1);
  }
  const sorted = Array.from(counts.entries()).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  const top = sorted.slice(0, maxCategories);
  const rest = sorted.slice(maxCategories).reduce((sum, [, count]) => sum + count, 0);
  if (rest > 0) top.push(['其他', rest]);

  return {
    total,
    slices: top.map(([label, count], idx) => ({
      key: label,
      label,
      count,
      percent: Math.round((count / total) * 100),
      color: OUTBOUND_PALETTE[idx % OUTBOUND_PALETTE.length],
    })),
  };
}

const DNS_OUTCOME_ORDER: readonly { key: string; label: string; color: string }[] = [
  { key: 'cache_hit', label: '缓存命中', color: 'var(--traffic-down, #087E8B)' },
  { key: 'fake_ip', label: 'Fake-IP', color: '#4F65E5' },
  { key: 'upstream_answer', label: '上游应答', color: 'var(--traffic-up, #6553B8)' },
  { key: 'nx_domain', label: 'NXDOMAIN', color: 'var(--warning, #8A5300)' },
  { key: 'error', label: '解析失败', color: 'var(--destructive, #B4233B)' },
];

export function summarizeDnsOutcomes(
  records: readonly GuiDnsQueryRecord[],
): { total: number; slices: DistributionSlice[] } {
  const total = records.length;
  if (total === 0) return { total: 0, slices: [] };

  const counts = new Map<string, number>();
  for (const rec of records) {
    const key = rec.outcome || 'upstream_answer';
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }

  const slices: DistributionSlice[] = [];
  for (const meta of DNS_OUTCOME_ORDER) {
    const count = counts.get(meta.key) ?? 0;
    if (count > 0) {
      slices.push({
        key: meta.key,
        label: meta.label,
        count,
        percent: Math.round((count / total) * 100),
        color: meta.color,
      });
      counts.delete(meta.key);
    }
  }
  for (const [key, count] of counts.entries()) {
    if (count > 0) {
      slices.push({
        key,
        label: key,
        count,
        percent: Math.round((count / total) * 100),
        color: '#7A869F',
      });
    }
  }
  return { total, slices };
}

export function buildDonutArcs(
  slices: readonly DistributionSlice[],
  total: number,
  radius: number,
): DonutArc[] {
  if (total <= 0 || slices.length === 0) return [];
  const circumference = 2 * Math.PI * radius;
  let offset = 0;
  return slices.map((slice) => {
    const length = (slice.count / total) * circumference;
    const arc: DonutArc = {
      ...slice,
      dashArray: `${length.toFixed(2)} ${(circumference - length).toFixed(2)}`,
      dashOffset: -offset,
    };
    offset += length;
    return arc;
  });
}

export function rankSessionTraffic(
  connections: readonly GuiConnectionItem[],
  mode: 'host' | 'process',
  limit = 5,
): { totalBytes: number; items: TrafficRankItem[] } {
  const byKey = new Map<string, number>();
  let totalBytes = 0;

  for (const conn of connections) {
    const bytes = Math.max(0, conn.bytesUp || 0) + Math.max(0, conn.bytesDown || 0);
    if (bytes <= 0) continue;
    const key = mode === 'process'
      ? (conn.processName?.trim() || '未知进程')
      : (conn.targetHost?.trim() || conn.sniffedHost?.trim() || conn.destination?.trim() || '未知目标');
    byKey.set(key, (byKey.get(key) ?? 0) + bytes);
    totalBytes += bytes;
  }

  if (totalBytes <= 0) return { totalBytes: 0, items: [] };

  const sorted = Array.from(byKey.entries())
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .slice(0, limit);

  return {
    totalBytes,
    items: sorted.map(([label, bytes]) => ({
      label,
      bytes,
      percent: Math.round((bytes / totalBytes) * 1000) / 10,
    })),
  };
}

export function buildNodeLatencySpread(
  groups: readonly PolicyGroup[],
  now: number,
  ready: boolean,
  maxItems = 8,
): NodeLatencySpread {
  if (!ready || groups.length === 0) {
    return { fastestMs: null, slowestMs: null, unreachableCount: 0, scaleMaxMs: 300, items: [] };
  }
  const policyTags = new Set(groups.map((g) => g.name));
  const latest = new Map<string, { delayMs: number | null; alive: boolean; checked: number }>();

  for (const group of groups) {
    for (const member of group.outbounds) {
      if (policyTags.has(member.tag)) continue;
      const checked = member.lastCheckedUnixMs ?? 0;
      if (checked <= 0 || now - checked > 300_000) continue;
      const prev = latest.get(member.tag);
      if (!prev || checked >= prev.checked) {
        latest.set(member.tag, {
          delayMs: member.alive === true && member.delayMs != null ? member.delayMs : null,
          alive: member.alive === true,
          checked,
        });
      }
    }
  }

  let unreachableCount = 0;
  const aliveItems: NodeLatencySpreadItem[] = [];
  for (const [tag, entry] of latest.entries()) {
    if (!entry.alive || entry.delayMs == null) {
      unreachableCount += 1;
    } else {
      aliveItems.push({
        tag,
        delayMs: entry.delayMs,
        minMs: entry.delayMs,
        maxMs: entry.delayMs,
        alive: true,
      });
    }
  }

  aliveItems.sort((a, b) => a.delayMs - b.delayMs || a.tag.localeCompare(b.tag));
  const fastestMs = aliveItems.length > 0 ? aliveItems[0].delayMs : null;
  const slowestMs = aliveItems.length > 0 ? aliveItems[aliveItems.length - 1].delayMs : null;
  const shown = aliveItems.slice(0, maxItems);
  const rawMax = Math.max(100, ...(shown.map((item) => item.delayMs)));
  const scaleMaxMs = Math.ceil(rawMax / 100) * 100;

  return {
    fastestMs,
    slowestMs,
    unreachableCount,
    scaleMaxMs,
    items: shown,
  };
}

/**
 * Build crisp SVG polyline + filled area paths for sparklines and mini area charts.
 * Preserves gaps when samples are null/NaN; returns empty strings if < 2 finite points.
 */
export function buildSparklinePaths(
  values: readonly (number | null | undefined)[],
  width: number,
  height: number,
  paddingY = 3,
  paddingX = 1.5,
): { line: string; area: string; max: number } {
  const finite = values.filter((v): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0);
  if (finite.length < 2) return { line: '', area: '', max: 0 };

  const max = Math.max(...finite, 0.0001);
  const usableW = Math.max(1, width - paddingX * 2);
  const usableH = Math.max(1, height - paddingY * 2);
  const stepX = values.length > 1 ? usableW / (values.length - 1) : usableW;

  const segments: { x: number; y: number }[][] = [];
  let current: { x: number; y: number }[] = [];
  for (let i = 0; i < values.length; i += 1) {
    const val = values[i];
    if (typeof val === 'number' && Number.isFinite(val) && val >= 0) {
      const x = paddingX + i * stepX;
      const y = paddingY + usableH * (1 - val / max);
      current.push({ x, y });
    } else if (current.length > 0) {
      segments.push(current);
      current = [];
    }
  }
  if (current.length > 0) segments.push(current);

  const lineParts: string[] = [];
  const areaParts: string[] = [];
  for (const seg of segments) {
    if (seg.length < 2) continue;
    const path = seg
      .map((pt, idx) => `${idx === 0 ? 'M' : 'L'} ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`)
      .join(' ');
    lineParts.push(path);
    const firstX = seg[0].x.toFixed(1);
    const lastX = seg[seg.length - 1].x.toFixed(1);
    areaParts.push(`${path} L ${lastX} ${height} L ${firstX} ${height} Z`);
  }

  return { line: lineParts.join(' '), area: areaParts.join(' '), max };
}
