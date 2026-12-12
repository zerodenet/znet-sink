import type { SubscriptionProfile } from '$lib/types/domain';
import { subscriptionUsage } from '$lib/features/mobile/subscription-usage';

/** One configuration, with zero or more historical update sources. No raw JSON in list IPC. */
export interface ConfigurationEntry {
  id: string;
  profileId: string | null;
  name: string;
  active: boolean;
  hasContent: boolean;
  format: string;
  path: string | null;
  updatedAtUnixMs: number;
  sources: SubscriptionProfile[];
  missingProfile: boolean;
}
export type ConfigurationKind = 'local' | 'subscription';
export function configurationKind(entry: ConfigurationEntry): ConfigurationKind {
  return entry.sources.length ? 'subscription' : 'local';
}
export function filterConfigurations(entries: ConfigurationEntry[], kind: string, query: string): ConfigurationEntry[] {
  const term = query.trim().toLowerCase();
  return entries.filter(entry => (kind === 'all' || configurationKind(entry) === kind)
    && (!term || [entry.name, entry.path, entry.profileId, ...entry.sources.map(source => source.name)]
      .some(value => value?.toLowerCase().includes(term))));
}
export function canonicalSubscriptionFormat(value: string): string {
  const format = value.trim().toLowerCase();
  if (['zero', 'zero-json', 'zero-base64-json', 'base64-json', 'znet-sink', 'znet-sink-base64'].includes(format)) return 'zero';
  if (format.includes('clash') || ['yaml', 'base64-yaml'].includes(format)) return 'clash';
  if (['uri', 'uri-list', 'base64-uri', 'nodes'].includes(format)) return 'uri';
  return format || 'auto';
}
export function subscriptionUsedBytes(source: SubscriptionProfile): number | null {
  return subscriptionUsage(source).used;
}

export function configurationOptions(entries: ConfigurationEntry[]): { value: string; label: string; disabled: boolean }[] {
  return entries.map(entry => ({ value: entry.id,
    label: `${entry.name}${entry.hasContent ? '' : ' · 待更新'}`,
    disabled: !entry.hasContent && !entry.sources.some(source => source.enabled),
  }));
}

/** A confirmed command stays authoritative when a later catalog read fails. */
export function acceptActivatedConfiguration(
  entries: ConfigurationEntry[], selectedId: string,
  profile: import('$lib/types/domain').ProxyConfigProfile,
): ConfigurationEntry[] {
  const sources = new Map<string, SubscriptionProfile>();
  for (const entry of entries.filter(item => item.id === selectedId || item.profileId === profile.id)) {
    for (const source of entry.sources) sources.set(source.id, { ...source, targetProxyConfigId: profile.id });
  }
  const confirmed: ConfigurationEntry = {
    id: `profile:${profile.id}`, profileId: profile.id, name: profile.name,
    active: true, hasContent: profile.content != null, format: profile.format,
    path: profile.path ?? null, updatedAtUnixMs: profile.updatedAtUnixMs,
    sources: [...sources.values()], missingProfile: false,
  };
  let inserted = false;
  const next = entries.flatMap(entry => {
    if (entry.id === selectedId || entry.profileId === profile.id) {
      if (inserted) return [];
      inserted = true; return [confirmed];
    }
    return [{ ...entry, active: false }];
  });
  return inserted ? next : [...next, confirmed];
}
