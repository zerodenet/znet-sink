import type { ConfigTargetCatalog } from '$lib/types/domain';
import type { ConfigProxyNode, PolicyGroup } from '$lib/types/gui-api';
import { DNS_DETOUR_ROUTE_FINAL } from './dns-config';

export interface DnsRouteTargetOption {
  tag: string;
  label: string;
  source?: string;
  targetType?: string;
  availability?: string;
  outboundUsable?: boolean;
  reason?: string | null;
}

/**
 * Project the host-owned unified target catalog into DNS detour options.
 * Preserves local/config endpoint ordering before groups and nodes, excludes
 * inbound-only endpoints from selectable detours, and keeps disabled/conflicted
 * metadata for existing-reference annotations.
 */
export function dnsTargetsFromCatalog(catalog: ConfigTargetCatalog): {
  selectable: DnsRouteTargetOption[];
  allByTag: Map<string, DnsRouteTargetOption>;
} {
  const selectable: DnsRouteTargetOption[] = [
    { tag: 'direct', label: '直接连接', source: 'builtin', targetType: 'builtin', availability: 'available', outboundUsable: true },
  ];
  const allByTag = new Map<string, DnsRouteTargetOption>([
    ['direct', selectable[0]],
    ['block', { tag: 'block', label: '阻断', source: 'builtin', targetType: 'builtin', availability: 'available', outboundUsable: true }],
  ]);

  for (const entry of catalog.targets) {
    if (entry.kind === 'direct' || entry.kind === 'reject') continue;
    if (!entry.tag || entry.tag === 'direct' || entry.tag === 'block') continue;
    const option: DnsRouteTargetOption = {
      tag: entry.tag,
      label: entry.label,
      source: entry.source,
      targetType: entry.targetType,
      availability: entry.availability,
      outboundUsable: entry.outboundUsable,
      reason: entry.reason,
    };
    allByTag.set(entry.tag, option);
    // Keep outbound-capable endpoints (including disabled ones with explicit label)
    // and outbound groups/nodes selectable, while excluding inbound-only and conflicted entries.
    const inboundOnly = entry.availability === 'inbound_only' || entry.directions?.outbound === false;
    const conflicted = entry.availability === 'conflict';
    if (!inboundOnly && !conflicted) {
      selectable.push(option);
    }
  }
  selectable.push(allByTag.get('block')!);
  return { selectable, allByTag };
}

// Match Zero's outbound projection. Never retain endpoint protocol data in the picker.
export function dnsEndpointOptions(rows: readonly unknown[] = []): DnsRouteTargetOption[] {
  const options: DnsRouteTargetOption[] = [];
  for (const row of rows) {
    if (!row || typeof row !== 'object' || !('tag' in row) || typeof row.tag !== 'string') continue;
    const tag = row.tag.trim();
    if (!tag) continue;
    if ('directions' in row) {
      const d = row.directions;
      if (!d || typeof d !== 'object' || !('outbound' in d) || d.outbound !== true) continue;
    }
    const disabled = 'enabled' in row && row.enabled === false;
    options.push({ tag, label: `端点 · ${tag}${disabled ? '（已停用）' : ''}` });
  }
  return options;
}

export function dnsRouteTargetOptions(
  nodes: ReadonlyArray<Pick<ConfigProxyNode, 'tag' | 'protocol'>>,
  groups: ReadonlyArray<Pick<PolicyGroup, 'name'>>,
  endpoints: readonly DnsRouteTargetOption[] = [],
): DnsRouteTargetOption[] {
  const seen = new Set(['direct', 'block', DNS_DETOUR_ROUTE_FINAL, '__znet_unset__']);
  function section(options: readonly DnsRouteTargetOption[]) {
    return options.filter(({ tag }) => {
      if (!tag || seen.has(tag)) return false;
      seen.add(tag);
      return true;
    }).sort((a, b) => a.tag.localeCompare(b.tag, 'zh-CN'));
  }
  return [
    { tag: 'direct', label: '直接连接' },
    ...section(endpoints),
    ...section(groups.map(({ name }) => ({ tag: name, label: `策略组 · ${name}` }))),
    ...section(nodes.map(({ tag, protocol }) => ({ tag, label: `出站 · ${tag} (${protocol})` }))),
    { tag: 'block', label: '阻断' },
  ];
}
