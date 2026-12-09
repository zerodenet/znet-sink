<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { RefreshCw, Search, Check } from '@lucide/svelte';
  import { Input } from '$lib/components/ui/input';
  import { Button } from '$lib/components/ui/button';
  import { endpointGateway } from '$lib/features/endpoints/client';
  import { EndpointSession } from '$lib/features/endpoints/session';
  import { catalogSupported } from '$lib/features/endpoints/policy';
  import { getAppErrorMessage, getClientCoreSnapshot } from '$lib/services/core';
  import type { ClientCoreSnapshot } from '$lib/types/gui-api';
  import EndpointCard from './EndpointCard.svelte';
  import EndpointDnsSummary from './EndpointDnsSummary.svelte';
  import type { TrafficView, TrafficSession } from '$lib/features/traffic/session';
  import { endpointObservation } from '$lib/features/endpoints/observation';
  import { endpointClientBinding } from '$lib/features/endpoints/traffic-navigation';
  import { supported } from '$lib/features/traffic/policy';
  let { trafficView, trafficSession, onTraffic, sourceIsVisible = () => true }: { trafficView?: TrafficView; trafficSession?: TrafficSession; sourceIsVisible?: () => boolean; onTraffic?: (visit: import('$lib/features/endpoints/traffic-navigation').EndpointTrafficVisit) => void } = $props();
  const session = new EndpointSession(endpointGateway, (next) => { view = next; });
  let view = $state(session.view);
  let query = $state('');
  let trafficReturnError = $state<string | null>(null);
  let returnSequence = 0;
  function showTraffic(visit: import('$lib/features/endpoints/traffic-navigation').EndpointTrafficVisit) {
    trafficReturnError = null; returnSequence++;
    onTraffic?.({ ...visit, restore: async () => {
      const sequence = ++returnSequence;
      const verified = await refreshHostAndDirectory();
      if (!mounted || sequence !== returnSequence || !sourceIsVisible()) return;
      if (!verified || !visit.isCurrent()) trafficReturnError = '原端点已变化、移除或目录尚未确认，未恢复旧详情；请重新选择当前端点。';
      else visit.restore();
    } });
  }
  const endpoints = $derived((view.catalog?.endpoints ?? []).filter(row => `${row.tag} ${row.protocol} ${row.endpoint_id}`.toLowerCase().includes(query.toLowerCase())));
  $effect(() => { if (sourceIsVisible()) trafficSession?.watch(endpoints.map(row => endpointObservation(row, trafficView?.rows ?? {}).key)); });
  let hostReady = $state(false);
  let hostError = $state<unknown>(null);
  let hostScope = $state<string | undefined>();
  let clientBinding = $state<string | undefined>();
  let hostRevision = -1;
  let hostListening = false;
  let scopeSequence = 0;
  let mounted = false;
  const panelError = $derived(hostError ? `${getAppErrorMessage(hostError,'客户端状态读取失败')} 客户端状态未确认，端点控制暂不可用。`
    : view.error ? getAppErrorMessage(view.error,'端点操作失败')
    : view.refreshError ? `${getAppErrorMessage(view.refreshError,'端点目录刷新失败')} 数据已过期，控制暂不可用。`
    : view.detailsError ? `${getAppErrorMessage(view.detailsError,'协议详情刷新失败')} 旧详情已隐藏。` : null);
  const panelStatus = $derived(hostError ? '状态未确认' : view.error ? '操作失败' : view.refreshError ? '同步失败'
    : view.detailsError ? '详情过期' : view.detailsLoading ? '读取详情' : view.loading ? '正在同步' : view.stale ? '待同步' : view.result ? '已生效' : '已同步');
  function scopeKeyOf(snapshot: ClientCoreSnapshot) {
    const { profileId, configRevision, coreInstanceId } = snapshot.scope;
    return JSON.stringify([profileId ?? null, configRevision, coreInstanceId, snapshot.scopeGeneration ?? null]);
  }
  async function refreshHostAndDirectory(): Promise<boolean> {
    let hostConfirmed = false;
    let observedBinding: string | undefined;
    const sequence = scopeSequence;
    try {
      const snapshot = await getClientCoreSnapshot();
      if (!mounted) return false;
      if (sequence === scopeSequence && snapshot.revision >= hostRevision) {
        const next = scopeKeyOf(snapshot);
        if (hostScope !== undefined && hostScope !== next) session.invalidate();
        hostScope = next;
        clientBinding = endpointClientBinding(snapshot);
        observedBinding = clientBinding;
        hostRevision = snapshot.revision;
        hostReady = hostListening;
        if (hostListening) hostError = null;
        hostConfirmed = hostListening && clientBinding !== undefined;
      }
    } catch (error) {
      if (!mounted) return false;
      if (sequence === scopeSequence) { hostReady = false; clientBinding = undefined; hostError = error; }
    }
    const directoryConfirmed = mounted && await session.refreshForNavigation();
    if (!hostConfirmed || !directoryConfirmed || !mounted) return false;
    // Bracket the directory read. This is a client observation guard, not a remote core CAS.
    try {
      const after = await getClientCoreSnapshot();
      if (!mounted || sequence !== scopeSequence || after.revision < hostRevision) return false;
      const afterBinding = endpointClientBinding(after);
      if (afterBinding !== observedBinding) {
        clientBinding = afterBinding; hostScope = scopeKeyOf(after); hostRevision = after.revision; session.invalidate(); return false;
      }
      return true;
    } catch (error) {
      if (mounted && sequence === scopeSequence) { hostReady = false; clientBinding = undefined; hostError = error; }
      return false;
    }
  }
  onMount(() => {
    mounted = true;
    let unlisten: (() => void) | undefined;
    // Poll only while this management view is mounted and visible. This also
    // works with kernels that have no endpoint event stream yet.
    const timer = setInterval(() => { if (!document.hidden && sourceIsVisible()) void session.refresh(false, true); }, 5000);
    const focused = () => { if (sourceIsVisible()) void session.refresh(false, true); };
    window.addEventListener('focus', focused);
    void listen<ClientCoreSnapshot>('client-core:updated', event => {
      if (event.payload.revision < hostRevision) return;
      hostRevision = event.payload.revision;
      clientBinding = endpointClientBinding(event.payload);
      const next = scopeKeyOf(event.payload);
      scopeSequence++;
      hostReady = true;
      hostError = null;
      if (hostScope !== next) { hostScope = next; session.invalidate(); if (sourceIsVisible()) void session.refresh(); }
    }).then(stop => {
      if (!mounted) { stop(); return; }
      unlisten = stop;
      hostListening = true;
      void refreshHostAndDirectory();
    }).catch(error => {
      if (!mounted) return;
      hostError = error;
      hostReady = false;
      void session.refresh();
    });
    return () => { mounted = false; clearInterval(timer); window.removeEventListener('focus', focused); unlisten?.(); session.dispose(); };
  });
</script>
<section class="endpoints-panel" aria-label="端点管理">
  <header>
    <div class="heading"><h2>端点</h2><span class="count">{view.catalog?.endpoints.length ?? '—'}</span></div>
    {#if view.catalog && catalogSupported(view.catalog)}
      <label class="search"><Search size={15} aria-hidden="true" /><Input class="pl-8" aria-label="搜索端点" placeholder="搜索端点" bind:value={query} /></label>
    {/if}
    <div class="toolbar">
      <span class="panel-status" class:failed={!!panelError} class:confirmed={!!view.result && !panelError}
        role={panelError ? 'alert' : 'status'} aria-label="端点目录状态"
        title={panelError ?? view.result ?? (view.stale ? '保留上次观测，等待目录确认；控制暂不可用。' : '端点目录已同步')}>
        {#if view.result && !panelError}<Check size={13}/>{:else}<i></i>{/if}
        <span>{panelStatus}</span>
        {#if panelError}<span class="sr-only">{panelError}</span>{/if}
      </span>
      <Button variant="ghost" size="icon-sm" aria-label="刷新端点" title="刷新端点" disabled={view.loading || !!view.busy} onclick={() => refreshHostAndDirectory()}>
        <RefreshCw size={15} class={view.loading ? 'animate-spin' : ''} />
      </Button>
    </div>
  </header>
  <div class="endpoint-content desk-card">
    <EndpointDnsSummary />
    {#if view.busy}<p role="status" class="sr-only">正在等待内核确认</p>{/if}
    {#if panelError}
      <div role="alert" class="panel-error-banner">
        <span>{panelError}</span>
        <Button variant="outline" size="sm" disabled={view.loading || !!view.busy} onclick={() => refreshHostAndDirectory()}>重试</Button>
      </div>
    {/if}
    {#if view.catalog && !catalogSupported(view.catalog)}
      <p class="empty">当前内核未声明兼容的端点目录能力。普通节点仍可在策略组和全部节点中使用；升级至支持端点目录的内核后可管理端点。</p>
    {:else if view.catalog}
      {#if trafficReturnError}<p role="status">{trafficReturnError}</p>{/if}
      <div class="endpoint-grid">
        {#each endpoints as endpoint (endpoint.core_instance_id + ':' + endpoint.endpoint_id)}
          <EndpointCard {endpoint} onTraffic={onTraffic ? showTraffic : undefined} clientBinding={hostReady ? clientBinding : undefined} verifyCurrent={refreshHostAndDirectory} onUserInteraction={()=>{returnSequence++;}} observation={endpointObservation(endpoint, trafficView?.rows ?? {}).observation} observationAvailable={supported(trafficView?.discovery ?? null)} observationStale={trafficView?.stale ?? true} pending={view.busy === endpoint.endpoint_id} traffic={view.traffic[endpoint.endpoint_id]} stale={view.stale} details={view.details?.endpoint_id === endpoint.endpoint_id ? view.details : null} detailsError={view.detailsError ?? view.refreshError} catalog={view.catalog} disabled={!hostReady || view.stale || !!view.busy} inspecting={view.loading || view.detailsLoading} onAction={(row, action) => { void session.act(row, action); }} onInspect={row => { void session.inspect(row); }}
            onPreviewRestoration={row => session.previewRestoration(row)}
            onApplyRestoration={(plan, mode) => session.applyRestoration(plan, mode)}
            onReconcileRestoration={() => session.reconcileRestoration()}
            restoration={view.restoration?.target.endpointId === endpoint.endpoint_id && view.restoration.target.profileId === view.catalog?.profileId ? view.restoration : null} />
        {:else}<p class="empty">{query ? '无匹配端点' : '当前内核配置没有声明端点'}</p>{/each}
      </div>
    {:else if view.loading}<p class="empty">正在读取内核端点目录…</p>
    {:else}
      <div class="empty-error">
        <p class="empty">{panelError ?? '无法获取端点目录，请确认内核已启动后重试。'}</p>
        <Button variant="outline" size="sm" disabled={view.loading} onclick={() => refreshHostAndDirectory()}>重新加载</Button>
      </div>
    {/if}
  </div>
</section>
<style>
  .endpoints-panel { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  header { display: flex; flex: none; flex-wrap: wrap; align-items: center; gap: 8px; padding-bottom: 8px; }
  h2 { font-size: 14px; font-weight: 600; }
  p { margin: 8px 0; font-size: 12px; color: var(--muted-foreground); }
  .search { display: flex; flex: 1 1 120px; max-width: 320px; align-items: center; margin-left: auto; }
  .toolbar { margin-left: auto; }
  .search + .toolbar { margin-left: 0; }
  .endpoint-content { flex: 1; min-height: 0; overflow: auto; scrollbar-gutter: stable; padding: 12px; }
  .heading,.toolbar,.panel-status { display:flex; align-items:center; gap:8px; } .count { font-size:11px; color:var(--muted-foreground); background:var(--muted); border-radius:5px; padding:2px 6px; } .panel-status { width:8em; font-size:11px; white-space:nowrap; color:var(--muted-foreground); } .panel-status i { width:6px; height:6px; border-radius:50%; background:currentColor; flex-shrink:0; } .panel-status.failed { color:var(--destructive); } .panel-status.confirmed { color:var(--success,#16a34a); } .search { position:relative; color:var(--muted-foreground); } .search > :global(svg) { position:absolute; left:10px; pointer-events:none; }
  .endpoint-grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(100%,300px),1fr)); gap:10px; } .empty { padding:24px 0; }
  .panel-error-banner { display:flex; align-items:center; justify-content:space-between; gap:10px; margin-bottom:10px; padding:8px 10px; border:1px solid color-mix(in srgb,var(--destructive) 28%,transparent); border-radius:8px; background:color-mix(in srgb,var(--destructive) 6%,transparent); color:var(--destructive); font-size:12px; }
  .empty-error { display:flex; flex-direction:column; align-items:center; gap:8px; padding:24px 0; }
  .empty-error .empty { padding:0; }
</style>
