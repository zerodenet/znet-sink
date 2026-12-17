<script lang="ts">
  import type { ProxyConfig } from '$lib/types/domain';
  import { pluginLabel } from '$lib/features/configuration/catalog';
  import { describeSubscriptionInterval } from '$lib/features/configuration/subscription-interval';
  import { subscriptionUsage } from '$lib/features/mobile/subscription-usage';
  import { formatSubscriptionFailure, type FormattedConfigFailure } from '$lib/services/config-errors';
  import { Button } from '$lib/components/ui/button';

  let {
    config,
    busy,
    canEdit,
    canOpenPlugin,
    operationFailure = null,
    onupdate,
    onedit,
    ondetach,
    onplugin,
  }: {
    config: ProxyConfig;
    busy: boolean;
    canEdit: boolean;
    canOpenPlugin: boolean;
    operationFailure?: FormattedConfigFailure | null;
    onupdate: () => void;
    onedit: () => void;
    ondetach: () => void;
    onplugin: () => void;
  } = $props();

  const sub = $derived(config.subscription ?? null);
  const managed = $derived(config.managedSource ?? null);
  const usage = $derived(sub ? subscriptionUsage(sub) : null);
  const used = $derived(usage?.used ?? null);
  const ratio = $derived(usage?.percent ?? null);
  const failure = $derived(operationFailure ?? formatSubscriptionFailure(sub));

  function bytes(value: number | null | undefined): string {
    if (value == null) return '未知';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let unit = 0;
    let current = value;
    while (current >= 1024 && unit < units.length - 1) {
      current /= 1024;
      unit++;
    }
    return `${unit ? current.toFixed(1) : current} ${units[unit]}`;
  }

  function date(value: number): string {
    return new Date(value).toLocaleString('zh-CN');
  }
</script>

{#if sub || managed}
  <section class="source" aria-label={`订阅属性 ${config.name}`}>
    <div class="source-heading">
      <strong>{config.name}</strong>
      <span class="source-badge">
        {managed ? `由 ${pluginLabel(managed.pluginId)} 托管` : 'URL 订阅'}
      </span>
    </div>
    {#if sub && !managed}
      <p class="metadata">更新地址：{sub.url}</p>
    {/if}
    {#if managed}
      <div class="metadata">来源：{managed.sourceName ?? managed.providerId}{managed.sealed ? '（密封只读）' : ''}</div>
    {/if}
    {#if sub}
      <div class="metadata">
        {sub.nodeCount == null ? '节点数未知' : `${sub.nodeCount} 个节点`} · {managed
          ? '由插件更新'
          : !sub.enabled
            ? '自动更新已停用'
            : describeSubscriptionInterval(sub.updateIntervalSecs ?? 0)}
      </div>
      <div class="metadata" aria-label="来源同步时间">
        同步：{sub.lastUpdatedAtUnixMs ? date(sub.lastUpdatedAtUnixMs) : '尚未成功更新'}
      </div>
      {#if sub.expireAtUnixMs != null}
        <div class="metadata">
          到期：{date(sub.expireAtUnixMs)}（{sub.expireAtUnixMs < Date.now()
            ? '已到期'
            : `剩 ${Math.ceil((sub.expireAtUnixMs - Date.now()) / 86_400_000)} 天`}）
        </div>
      {/if}
      {#if used != null || sub.totalBytes != null}
        <div class="usage">
          已用 {bytes(used)} / 总量 {bytes(usage?.total)}{#if ratio != null}<span>{ratio.toFixed(1)}%</span>{/if}
        </div>
        {#if ratio != null}
          <progress value={ratio} max="100" aria-label="订阅流量使用比例"></progress>
        {/if}
      {/if}
      {#if failure}
        <div role="alert" class="source-error" class:warn={failure.isUnknown}>
          <span>{failure.summary}</span>
          {#if failure.technicalDetails && failure.technicalDetails !== failure.summary}
            <details class="source-tech">
              <summary>技术详情</summary>
              <pre>{failure.technicalDetails}</pre>
            </details>
          {/if}
        </div>
      {/if}
    {/if}
    <div class="source-actions">
      {#if managed}
        <Button size="sm" variant="outline" disabled={!canOpenPlugin} onclick={onplugin}>前往来源插件</Button>
      {:else if sub}
        <Button size="sm" variant="outline" disabled={busy || !canEdit} onclick={onupdate}>立即更新</Button>
        <Button size="sm" variant="ghost" disabled={busy || !canEdit} onclick={onedit}>编辑订阅属性</Button>
        {#if config.content != null}
          <Button size="sm" variant="ghost" disabled={busy || !canEdit} onclick={ondetach}>取消订阅（保留配置）</Button>
        {/if}
      {/if}
    </div>
  </section>
{/if}

<style>
  .source { display: grid; gap: 8px; padding-top: 12px; border-top: 1px solid var(--border); min-width: 0; }
  .source-heading { display: flex; gap: 8px; flex-wrap: wrap; align-items: baseline; overflow-wrap: anywhere; }
  .source-badge { color: var(--muted-foreground); font-size: 11px; }
  .metadata { color: var(--muted-foreground); font-size: 12px; overflow-wrap: anywhere; }
  .usage { display: flex; flex-wrap: wrap; gap: 8px; font-size: 12px; font-variant-numeric: tabular-nums; }
  progress { width: 100%; height: 5px; accent-color: var(--primary); }
  .source-actions { display: flex; gap: 6px; flex-wrap: wrap; }
  .source-error { display: flex; flex-direction: column; gap: 6px; padding: 8px 10px; border-radius: 6px; border: 1px solid color-mix(in srgb, var(--destructive) 24%, transparent); background: color-mix(in srgb, var(--destructive) 7%, var(--card)); color: var(--foreground); font-size: 12px; line-height: 18px; overflow-wrap: anywhere; }
  .source-error.warn { border-color: color-mix(in srgb, var(--warning) 35%, transparent); background: color-mix(in srgb, var(--warning) 8%, var(--card)); }
  .source-tech { font-size: 11px; color: var(--muted-foreground); }
  .source-tech summary { cursor: pointer; user-select: none; }
  .source-tech pre { margin: 4px 0 0; padding: 6px 8px; border-radius: 5px; background: var(--muted); color: var(--foreground); font-family: var(--font-mono); font-size: 10.5px; white-space: pre-wrap; overflow-wrap: anywhere; max-height: 110px; overflow: auto; }
</style>
