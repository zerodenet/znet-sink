import type { AppUiPageConfig } from '$lib/types/app-config';
import type { PluginWidgetView } from '$lib/services/plugins';

export type BuiltinOverviewWidgetId =
  | 'network_summary'
  | 'kpi_strip'
  | 'traffic_trend'
  | 'outbound_connections'
  | 'dns_outcomes'
  | 'policy_active_nodes'
  | 'top_traffic_hosts'
  | 'memory_trend'
  | 'node_latency_spread';

export type PluginOverviewWidgetId = `plugin:${string}:${string}`;

export type OverviewWidgetId = BuiltinOverviewWidgetId | PluginOverviewWidgetId;

export interface OverviewWidgetMeta {
  id: OverviewWidgetId;
  title: string;
  description: string;
  span: 'full' | 'third';
  defaultVisible: boolean;
  /** High-frequency core widgets vs optional deep observation widgets vs plugin-provided declarative widgets. */
  tier: 'high' | 'optional' | 'plugin';
  requiresFeature?: 'device_load_v1' | 'dns_query_events_v1';
  pluginWidget?: PluginWidgetView;
}

/**
 * Registered overview observation widgets.
 *
 * Per `.engineering/application-configuration.md#desktop-ui-composition`,
 * widget registration is strictly separated from per-page placement overrides
 * stored in `AppConfig.ui.pages`.
 */
export const OVERVIEW_WIDGET_REGISTRY: readonly OverviewWidgetMeta[] = [
  {
    id: 'network_summary',
    title: '出口网络与自测',
    description: '当前出口 IP 与归属地、DNS 接管模式、运行自测状态与手动网络检查',
    span: 'full',
    defaultVisible: true,
    tier: 'high',
  },
  {
    id: 'kpi_strip',
    title: '关键指标速览',
    description: '下载、上传、活跃连接、主出口延迟与宿主机 CPU 迷你趋势',
    span: 'full',
    defaultVisible: true,
    tier: 'high',
  },
  {
    id: 'traffic_trend',
    title: '实时流量趋势',
    description: '实时上下行速率面积图与内核累计流量',
    span: 'full',
    defaultVisible: true,
    tier: 'high',
  },
  {
    id: 'outbound_connections',
    title: '各出站连接分布',
    description: '按出站实时统计当前活跃连接占比',
    span: 'third',
    defaultVisible: true,
    tier: 'high',
  },
  {
    id: 'dns_outcomes',
    title: 'DNS 查询结果',
    description: '近期 DNS 缓存命中、Fake-IP、上游应答与失败分布',
    span: 'third',
    defaultVisible: true,
    tier: 'high',
    requiresFeature: 'dns_query_events_v1',
  },
  {
    id: 'policy_active_nodes',
    title: '策略组当前节点',
    description: '各策略组当前确认的出口链路、延迟与被动隔离状态',
    span: 'third',
    defaultVisible: true,
    tier: 'high',
  },
  {
    id: 'top_traffic_hosts',
    title: '流量排行',
    description: '按当前会话连接样本排行域名或进程流量',
    span: 'third',
    defaultVisible: false,
    tier: 'optional',
  },
  {
    id: 'memory_trend',
    title: '内存与进程趋势',
    description: 'Zero 进程 RSS 与系统/cgroup 内存占用趋势',
    span: 'third',
    defaultVisible: false,
    tier: 'optional',
    requiresFeature: 'device_load_v1',
  },
  {
    id: 'node_latency_spread',
    title: '节点延迟分布',
    description: '各节点近期测速延迟刻度分布与超时计数',
    span: 'full',
    defaultVisible: false,
    tier: 'optional',
  },
] as const;

const REGISTERED_IDS = new Set<string>(OVERVIEW_WIDGET_REGISTRY.map((w) => w.id));

export const DEFAULT_OVERVIEW_WIDGETS: readonly OverviewWidgetId[] = OVERVIEW_WIDGET_REGISTRY
  .filter((widget) => widget.defaultVisible)
  .map((widget) => widget.id);

export function pluginOverviewWidgetId(pluginId: string, widgetId: string): PluginOverviewWidgetId {
  return `plugin:${pluginId}:${widgetId}`;
}

export function isPluginOverviewWidgetId(id: string): id is PluginOverviewWidgetId {
  return id.startsWith('plugin:');
}

export function pluginWidgetMetaList(widgets?: readonly PluginWidgetView[]): OverviewWidgetMeta[] {
  if (!widgets?.length) return [];
  const seen = new Set<string>();
  const items: OverviewWidgetMeta[] = [];
  for (const widget of widgets) {
    const id = pluginOverviewWidgetId(widget.plugin_id, widget.id);
    if (seen.has(id)) continue;
    seen.add(id);
    items.push({
      id,
      title: widget.title,
      description: widget.description || `由插件 ${widget.plugin_name} 提供的声明式概览卡片`,
      span: widget.span === 'full' ? 'full' : 'third',
      defaultVisible: false,
      tier: 'plugin',
      pluginWidget: widget,
    });
  }
  return items;
}

export function getWidgetMeta(
  id: OverviewWidgetId,
  extraMeta?: readonly OverviewWidgetMeta[],
): OverviewWidgetMeta {
  return (
    OVERVIEW_WIDGET_REGISTRY.find((item) => item.id === id) ??
    extraMeta?.find((item) => item.id === id) ??
    OVERVIEW_WIDGET_REGISTRY[0]
  );
}

export function isSameWidgetOrder(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((item, index) => item === b[index]);
}

/**
 * Resolve visible overview widgets from optional `AppConfig.ui.pages.overview`.
 * When no override exists, returns the built-in high-frequency default layout.
 * Plugin widgets are only resolved when currently registered by an enabled plugin.
 */
export function resolveOverviewWidgets(
  pages?: Record<string, AppUiPageConfig> | null,
  extraMeta?: readonly OverviewWidgetMeta[],
): OverviewWidgetId[] {
  const override = pages?.overview;
  if (!override) return [...DEFAULT_OVERVIEW_WIDGETS];
  const extraIds = extraMeta?.length ? new Set<string>(extraMeta.map((item) => item.id)) : null;
  const seen = new Set<OverviewWidgetId>();
  const resolved: OverviewWidgetId[] = [];
  for (const raw of override.widgets ?? []) {
    if ((REGISTERED_IDS.has(raw) || extraIds?.has(raw)) && !seen.has(raw as OverviewWidgetId)) {
      const id = raw as OverviewWidgetId;
      seen.add(id);
      resolved.push(id);
    }
  }
  return resolved;
}

/**
 * Build the minimal `AppConfig.ui.pages` map after saving an overview layout edit.
 * Matches `.engineering/application-configuration.md`: omit `overview` when it
 * matches the built-in default so the default layout is never copied into config.
 */
export function buildOverviewPagesPatch(
  currentPages: Record<string, AppUiPageConfig> | undefined | null,
  nextWidgets: readonly OverviewWidgetId[],
): Record<string, AppUiPageConfig> {
  const next: Record<string, AppUiPageConfig> = { ...(currentPages ?? {}) };
  if (isSameWidgetOrder(nextWidgets, DEFAULT_OVERVIEW_WIDGETS)) {
    delete next.overview;
  } else {
    next.overview = { widgets: [...nextWidgets] };
  }
  return next;
}
