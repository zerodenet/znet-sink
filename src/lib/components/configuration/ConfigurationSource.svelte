<script lang="ts">
  import type { ProxyConfig } from '$lib/types/domain';
  import { pluginLabel } from '$lib/features/configuration/catalog';
  import { describeSubscriptionInterval } from '$lib/features/configuration/subscription-interval';
  import { subscriptionUsage } from '$lib/features/mobile/subscription-usage';
  import { subscriptionHistory } from '$lib/services/subscription-outcome.svelte';
  import { Button } from '$lib/components/ui/button';

  let {
    config,
    unconfirmed,
    busy,
    canEdit,
    canOpenPlugin,
    onupdate,
    onedit,
    ondetach,
    onplugin,
  }: {
    config: ProxyConfig;
    unconfirmed: boolean;
    busy: boolean;
    canEdit: boolean;
    canOpenPlugin: boolean;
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
  const failure = $derived(subscriptionHistory(sub));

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
        <p role="alert" class="source-error">{failure.message}</p>
      {/if}
    {/if}
    <div class="source-actions">
      {#if managed}
        <Button size="sm" variant="outline" disabled={!canOpenPlugin} onclick={onplugin}>前往来源插件</Button>
      {:else if sub}
        <Button size="sm" variant="outline" disabled={busy || !canEdit || unconfirmed} onclick={onupdate}>立即更新</Button>
        <Button size="sm" variant="ghost" disabled={busy || !canEdit || unconfirmed} onclick={onedit}>编辑订阅属性</Button>
        {#if config.content != null}
          <Button size="sm" variant="ghost" disabled={busy || !canEdit || unconfirmed} onclick={ondetach}>取消订阅（保留配置）</Button>
        {/if}
      {/if}
    </div>
    {#if unconfirmed && !managed}
      <p class="metadata">上一次订阅应用结果尚未确认，暂不能更新。可刷新配置列表查看最新状态。</p>
    {/if}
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
  .source-error { color: var(--destructive); font-size: 12px; overflow-wrap: anywhere; }
</style>
