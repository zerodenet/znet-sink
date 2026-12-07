<script lang="ts">
  import type { SubscriptionProfile } from '$lib/types/domain';
  import { pluginLabel } from '$lib/features/configuration/catalog';
  import { describeSubscriptionInterval } from '$lib/features/configuration/subscription-interval';
  import { subscriptionUsage, subscriptionFailureSummary } from '$lib/features/mobile/subscription-usage';
  import { Button } from '$lib/components/ui/button';
  let { source, busy, canRemove, canOpenPlugin, onupdate, onabandon, onedit, onremove, onplugin, onmanage }: {
    source: SubscriptionProfile; busy: boolean; canRemove: boolean; canOpenPlugin: boolean;
    onupdate: () => void; onabandon?: () => void; onedit: () => void; onremove: () => void; onplugin: () => void; onmanage: () => void;
  } = $props();
  const usage = $derived(subscriptionUsage(source));
  const used = $derived(usage.used);
  const ratio = $derived(usage.percent);
  const failure = $derived(subscriptionFailureSummary(source.lastError));
  function bytes(value: number | null | undefined): string {
    if (value == null) return '未知';
    const units = ['B', 'KB', 'MB', 'GB', 'TB']; let unit = 0;
    while (value >= 1024 && unit < units.length - 1) { value /= 1024; unit++; }
    return `${unit ? value.toFixed(1) : value} ${units[unit]}`;
  }
  function date(value: number): string { return new Date(value).toLocaleString('zh-CN'); }
</script>
<section class="source" aria-label={`更新来源 ${source.name}`}>
  <div class="source-heading"><strong>{source.name}</strong><span class="source-badge">{source.managedSource ? `由 ${pluginLabel(source.managedSource.pluginId)} 托管` : 'URL 订阅'}</span></div>
  {#if !source.managedSource}<p class="metadata">更新地址：{source.url}</p>{/if}
  {#if source.managedSource}<div>来源: {source.managedSource.sourceName ?? source.managedSource.providerId}</div>{/if}
  <div class="metadata">{source.nodeCount == null ? '节点数未知' : `${source.nodeCount} 个节点`} · {source.managedSource ? '由插件更新' : !source.enabled ? '来源已停用' : describeSubscriptionInterval(source.updateIntervalSecs ?? 0)}</div>
  <div class="metadata" aria-label="来源同步时间">同步: {source.lastSyncAtUnixMs ? date(source.lastSyncAtUnixMs) : '尚未成功更新'}</div>
  {#if source.expireAtUnixMs != null}<div class="metadata">到期: {date(source.expireAtUnixMs)}（{source.expireAtUnixMs < Date.now() ? '已到期' : `剩 ${Math.ceil((source.expireAtUnixMs - Date.now()) / 86_400_000)} 天`}）</div>{/if}
  {#if used != null || source.totalBytes != null}
    <div class="usage">已用 {bytes(used)} / 总量 {bytes(usage.total)}{#if ratio != null}<span>{ratio.toFixed(1)}%</span>{/if}</div>
    {#if ratio != null}<progress value={ratio} max="100" aria-label="订阅流量使用比例"></progress>{/if}
  {/if}
  {#if failure}<p role="alert" class="source-error">{failure.message}</p>{/if}
  <div class="source-actions">
    {#if source.managedSource}<Button size="sm" variant="outline" disabled={!canOpenPlugin} onclick={onplugin}>前往来源插件</Button>
    {:else}
      {#if failure?.unknown && onabandon}
        <Button size="sm" disabled={busy} onclick={onabandon}>忽略并解锁</Button>
      {/if}
      <Button size="sm" variant="outline" disabled={busy || failure?.unknown} onclick={onupdate}>更新来源</Button>
      <Button size="sm" variant="ghost" disabled={busy} onclick={onedit}>编辑来源设置</Button>
      <Button size="sm" variant="ghost" disabled={busy || !canRemove} onclick={onremove}>移除来源</Button>
      <Button size="sm" variant="outline" disabled={busy} onclick={onmanage}>来源状态与结果核对</Button>
    {/if}
  </div>
</section>
<style>
  .source { display:grid; gap:8px; padding-top:12px; border-top:1px solid var(--border); min-width:0; }
  .source-heading { display:flex; gap:8px; flex-wrap:wrap; align-items:baseline; overflow-wrap:anywhere; }
  .source-badge { color:var(--muted-foreground); font-size:11px; }
  .metadata { color:var(--muted-foreground); font-size:12px; overflow-wrap:anywhere; }
  .usage { display:flex; flex-wrap:wrap; gap:8px; font-size:12px; font-variant-numeric:tabular-nums; }
  progress { width:100%; height:5px; accent-color:var(--primary); }
  .source-actions { display:flex; gap:4px; flex-wrap:wrap; }
  .source-error { color:var(--destructive); font-size:12px; overflow-wrap:anywhere; }
</style>
