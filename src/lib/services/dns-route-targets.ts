import type { ConfigProxyNode, PolicyGroup } from '$lib/types/gui-api';
import { DNS_DETOUR_ROUTE_FINAL } from './dns-config';

export interface DnsRouteTargetOption {
  tag: string;
  label: string;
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
