import type { ManagedSource, ProxyConfig, SubscriptionOptions } from '$lib/types/domain';
import { subscriptionUsage } from '$lib/features/mobile/subscription-usage';

export type ConfigurationKind = 'local' | 'subscription' | 'managed';

export function configurationKind(config: ProxyConfig): ConfigurationKind {
  if (config.managedSource) return 'managed';
  return config.subscription ? 'subscription' : 'local';
}

export function filterConfigurations(
  configs: ProxyConfig[],
  kind: string,
  query: string,
): ProxyConfig[] {
  const term = query.trim().toLowerCase();
  return configs.filter((config) => (kind === 'all' || configurationKind(config) === kind)
    && (!term || [
      config.name,
      config.id,
      config.subscription?.url,
      config.managedSource?.sourceName,
      config.managedSource?.pluginId,
    ].some((value) => value?.toLowerCase().includes(term))));
}

export function pluginLabel(pluginId: string): string {
  const parts = pluginId.split('.').filter(Boolean);
  const part = parts.at(-1) === 'znet-sink' ? parts.at(-2) : parts.at(-1);
  return (part ?? pluginId)
    .split(/[-_]/)
    .map((value) => value.charAt(0).toUpperCase() + value.slice(1))
    .join(' ');
}

export function canonicalSubscriptionFormat(value: string): string {
  const format = value.trim().toLowerCase();
  if (['zero', 'zero-json', 'zero-base64-json', 'base64-json', 'znet-sink', 'znet-sink-base64'].includes(format)) {
    return 'zero-base64-json';
  }
  if (format.includes('clash') || ['yaml', 'base64-yaml'].includes(format)) {
    return 'clash-yaml';
  }
  if (['uri', 'uri-list', 'base64-uri', 'nodes'].includes(format)) return 'uri';
  return format || 'auto';
}

export function subscriptionUsedBytes(sub: SubscriptionOptions): number | null {
  return subscriptionUsage(sub).used;
}

export function configurationOptions(
  configs: ProxyConfig[],
): { value: string; label: string; disabled: boolean }[] {
  return configs.map((config) => ({
    value: config.id,
    label: `${config.name}${config.content != null ? '' : ' · 待更新'}`,
    disabled: config.content == null,
  }));
}

export type { ManagedSource, ProxyConfig, SubscriptionOptions };
