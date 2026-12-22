<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { RefreshCw, Search, Check, Plus, Network, MoreHorizontal, Pencil, Trash2 } from '@lucide/svelte';
  import { Input } from '$lib/components/ui/input';
  import { Button } from '$lib/components/ui/button';
  import { endpointGateway } from '$lib/features/endpoints/client';
  import type { EndpointPolicySummary, UserEndpoint } from '$lib/features/endpoints/library';
  import { EndpointSession } from '$lib/features/endpoints/session';
  import { catalogSupported } from '$lib/features/endpoints/policy';
  import { getAppErrorMessage, getClientCoreSnapshot } from '$lib/services/core';
  import { coreEvents } from '$lib/services/core-events.svelte';
  import { store } from '$lib/services/store.svelte';
  import type { ClientCoreSnapshot } from '$lib/types/gui-api';
  import EndpointCard from './EndpointCard.svelte';
  import EndpointDnsSummary from './EndpointDnsSummary.svelte';
  import EndpointEditor from './EndpointEditor.svelte';
  import type { TrafficView, TrafficSessionController } from '$lib/features/traffic/session';
  import { endpointObservation } from '$lib/features/endpoints/observation';
  import { endpointClientBinding } from '$lib/features/endpoints/traffic-navigation';
  import { supported } from '$lib/features/traffic/policy';
  import { useTrafficWorkspace } from '$lib/features/traffic/context';
  let { trafficView, trafficSession, onTraffic, sourceIsVisible = () => true }: { trafficView?: TrafficView; trafficSession?: TrafficSessionController; sourceIsVisible?: () => boolean; onTraffic?: (visit: import('$lib/features/endpoints/traffic-navigation').EndpointTrafficVisit) => void } = $props();
  const workspace = useTrafficWorkspace();
  const session = new EndpointSession(endpointGateway, (next) => { view = next; }, workspace.endpointTraffic);
  let view = $state.raw(session.view);
  let query = $state('');
  let userEndpoints = $state<UserEndpoint[]>([]);
  let policySummaries = $state<EndpointPolicySummary[]>([]);
  const policyByTag = $derived(new Map(policySummaries.map((item) => [item.tag, item])));
  let userBusy = $state(false);
  let editor = $state<EndpointEditor | null>(null);
  let dnsSummary = $state<EndpointDnsSummary | null>(null);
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
  const userTags = $derived(new Set(userEndpoints.map((row) => row.tag)));
  const runtimeTags = $derived(new Set((view.catalog?.endpoints ?? []).map((row) => row.tag)));
  const pendingLocalEndpoints = $derived(
    userEndpoints.filter(
      (row) =>
        !runtimeTags.has(row.tag) &&
        `${row.tag} ${row.protocol.type}`.toLowerCase().includes(query.toLowerCase()),
    ),
  );
  let lastWatchedEndpointKeys = '';
  let endpointSourceVisible = false;
  $effect(() => {
    const visible = sourceIsVisible();
    if (!visible) {
      endpointSourceVisible = false;
      return;
    }
    const keys = endpoints.map(row => endpointObservation(row, trafficView?.rows ?? {}).key);
    const sig = keys.join('\n');
    if (!endpointSourceVisible) {
      endpointSourceVisible = true;
      lastWatchedEndpointKeys = sig;
      trafficSession?.watch(keys);
      return;
    }
    if (sig === lastWatchedEndpointKeys) return;
    lastWatchedEndpointKeys = sig;
    trafficSession?.watch(keys);
  });
  $effect(() => {
    const tag = store.pendingEndpointEditTag;
    if (tag && sourceIsVisible() && editor && !userBusy) {
      store.pendingEndpointEditTag = null;
      void editor.edit(tag);
    }
  });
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
  let lastEndpointTick = 0;
  $effect(() => {
    const tick = coreEvents.endpointTick;
    if (tick > 0 && tick !== lastEndpointTick) {
      lastEndpointTick = tick;
      if (mounted && !document.hidden && sourceIsVisible()) {
        void session.refresh(false, true);
      }
    }
  });

  onMount(() => {
    mounted = true;
    let unlisten: (() => void) | undefined;
    let pollCounter = 0;
    // Prefer kernel `endpoint.stateChanged` pushes; keep a 60s safety reconcile
    // while the event stream is subscribed (10s fallback when offline/legacy).
    const timer = setInterval(() => {
      if (document.hidden || !sourceIsVisible()) return;
      pollCounter += 1;
      if (coreEvents.isSubscribed ? pollCounter % 12 !== 0 : pollCounter % 2 !== 0) return;
      void session.refresh(false, true);
    }, 5000);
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
    {#if (view.catalog && catalogSupported(view.catalog)) || userEndpoints.length}
      <div class="search">
        <Search size={15} aria-hidden="true" />
        <Input
          class="pl-8 pr-7"
          aria-label="搜索端点"
          placeholder="搜索端点"
          bind:value={query}
          onkeydown={(event) => { if (event.key === 'Escape' && query) { event.stopPropagation(); query = ''; } }}
        />
        {#if query}
          <button
            data-slot="surface-button"
            type="button"
            class="absolute right-1.5 top-1/2 -translate-y-1/2 inline-flex size-4.5 items-center justify-center rounded-full text-muted-foreground hover:bg-muted hover:text-foreground text-xs leading-none cursor-pointer"
            aria-label="清除搜索"
            title="清除搜索"
            onclick={() => (query = '')}
          >
            ×
          </button>
        {/if}
      </div>
    {/if}
    <div class="toolbar">
      <span class="panel-status" class:failed={!!panelError} class:confirmed={!!view.result && !panelError}
        role={panelError ? 'alert' : 'status'} aria-label="端点目录状态"
        title={panelError ?? view.result ?? (view.stale ? '保留上次观测，等待目录确认；控制暂不可用。' : '端点目录已同步')}>
        {#if view.result && !panelError}<Check size={13}/>{:else}<i></i>{/if}
        <span>{panelStatus}</span>
        {#if panelError}<span class="sr-only">{panelError}</span>{/if}
      </span>
      <EndpointDnsSummary bind:this={dnsSummary} onSummaries={(rows) => { policySummaries = rows; }} />
      <Button variant="outline" size="sm" aria-label="创建端点" disabled={userBusy || !!view.busy} onclick={() => void editor?.edit(null)}>
        <Plus size={14} />
        <span>创建端点</span>
      </Button>
      <Button variant="ghost" size="icon-sm" aria-label="刷新端点" title="刷新端点" disabled={view.loading || !!view.busy} onclick={() => { void dnsSummary?.refresh(); void refreshHostAndDirectory(); }}>
        <RefreshCw size={15} class={view.loading ? 'animate-spin' : ''} />
      </Button>
    </div>
  </header>
  <div class="endpoint-content desk-card">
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
      {#if trafficReturnError}
        <div role="status" class="traffic-return-notice">
          <span>{trafficReturnError}</span>
          <Button variant="ghost" size="xs" onclick={() => (trafficReturnError = null)}>关闭</Button>
        </div>
      {/if}
      <div class="endpoint-grid">
        {#each endpoints as endpoint (endpoint.core_instance_id + ':' + endpoint.endpoint_id)}
          <EndpointCard {endpoint} onTraffic={onTraffic ? showTraffic : undefined} clientBinding={hostReady ? clientBinding : undefined} verifyCurrent={refreshHostAndDirectory} onUserInteraction={()=>{returnSequence++;}} observation={endpointObservation(endpoint, trafficView?.rows ?? {}).observation} observationAvailable={supported(trafficView?.discovery ?? null)} observationStale={trafficView?.stale ?? true} pending={view.busy === endpoint.endpoint_id} traffic={view.traffic[endpoint.endpoint_id]} stale={view.stale} details={view.details?.endpoint_id === endpoint.endpoint_id ? view.details : null} detailsError={view.detailsError ?? view.refreshError} catalog={view.catalog} disabled={!hostReady || view.stale || !!view.busy} inspecting={view.loading || view.detailsLoading} onAction={(row, action) => { void session.act(row, action); }} onInspect={row => { void session.inspect(row); }}
            onPreviewRestoration={row => session.previewRestoration(row)}
            onApplyRestoration={(plan, mode) => session.applyRestoration(plan, mode)}
            onReconcileRestoration={() => session.reconcileRestoration()}
            onEditLocal={userTags.has(endpoint.tag) ? () => void editor?.edit(endpoint.tag) : undefined}
            onDeleteLocal={userTags.has(endpoint.tag) ? () => void editor?.remove(endpoint.tag) : undefined}
            localManagementDisabled={userBusy || !!view.busy}
            policySummary={policyByTag.get(endpoint.tag) ?? null}
            restoration={view.restoration?.target.endpointId === endpoint.endpoint_id && view.restoration.target.profileId === view.catalog?.profileId ? view.restoration : null} />
        {/each}

        {#if !endpoints.length && !userEndpoints.length}
          <div class="empty">
            <p>{query ? '无匹配端点' : '当前内核配置没有声明端点'}</p>
            {#if query}
              <Button variant="outline" size="sm" onclick={() => (query = '')}>清除搜索</Button>
            {/if}
          </div>
        {/if}
      </div>
    {:else if view.loading && !userEndpoints.length}<p class="empty">正在读取内核端点目录…</p>
    {:else if !panelError && !userEndpoints.length}
      <div class="empty-error">
        <p class="empty">{panelError ?? '无法获取端点目录，请确认内核已启动后重试。'}</p>
        <Button variant="outline" size="sm" disabled={view.loading} onclick={() => refreshHostAndDirectory()}>重新加载</Button>
      </div>
    {/if}
    {#if pendingLocalEndpoints.length}
      {#if !view.catalog || view.stale}<p role="status">运行状态未确认，仍可编辑本地端点配置。</p>{/if}
      <div class="endpoint-grid" aria-label="本地端点配置">
        {#each pendingLocalEndpoints as row (row.tag)}
          <article class="configured-card" aria-label={`本地端点 ${row.tag}`}>
            <div class="configured-head">
              <div class="configured-identity">
                <div class="configured-icon"><Network size={18} /></div>
                <div class="min-w-0">
                  <h3>{row.tag}</h3>
                  <span class="configured-proto">{row.protocol.type} · 本地端点</span>
                </div>
              </div>
              <details class="configured-options">
                <summary aria-label={`${row.tag} 更多操作`} title="更多操作"><MoreHorizontal size={17} /></summary>
                <div class="configured-menu">
                  <Button variant="ghost" size="sm" disabled={userBusy || !!view.busy} onclick={(event) => { event.currentTarget.closest('details')?.removeAttribute('open'); void editor?.edit(row.tag); }}><Pencil size={14} />编辑端点</Button>
                  <Button variant="ghost" size="sm" disabled={userBusy || !!view.busy} onclick={(event) => { event.currentTarget.closest('details')?.removeAttribute('open'); void editor?.remove(row.tag); }}><Trash2 size={14} />删除端点</Button>
                </div>
              </details>
            </div>
            <p class="configured-note">{!view.catalog || view.stale ? '本地配置已保存，运行状态待核对。' : row.enabled ? '已保存，将在配置应用后接入内核运行态。' : '已保存（当前为停用状态）。'}</p>
          </article>
        {/each}
      </div>
    {/if}
  </div>
  <EndpointEditor
    bind:this={editor}
    bind:busy={userBusy}
    disabled={!!view.busy}
    runtimeEndpoints={view.catalog?.endpoints ?? []}
    catalogCapabilities={view.catalog?.capabilities ?? null}
    onChange={(rows) => (userEndpoints = rows)}
    onSaved={() => { void dnsSummary?.refresh(); void refreshHostAndDirectory(); }}
  />
</section>
<style>
  .endpoints-panel { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  header { display: flex; flex: none; flex-wrap: wrap; align-items: center; gap: 8px; padding-bottom: 8px; }
  h2 { font-size: 14px; font-weight: 600; }
  p { margin: 8px 0; font-size: 12px; color: var(--muted-foreground); }
  .search { display: flex; flex: 1 1 120px; max-width: 320px; align-items: center; margin-left: auto; }
  .toolbar { margin-left: auto; }
  .search + .toolbar { margin-left: 0; }
  .endpoint-content { flex: 1; min-height: 0; overflow: auto; padding: 12px; }
  .heading,.toolbar,.panel-status { display:flex; align-items:center; gap:8px; } .count { font-size:11px; color:var(--muted-foreground); background:var(--muted); border-radius:5px; padding:2px 6px; } .panel-status { width:8em; font-size:11px; white-space:nowrap; color:var(--muted-foreground); } .panel-status i { width:6px; height:6px; border-radius:50%; background:currentColor; flex-shrink:0; } .panel-status.failed { color:var(--destructive); } .panel-status.confirmed { color:var(--success,#16a34a); } .search { position:relative; color:var(--muted-foreground); } .search > :global(svg) { position:absolute; left:10px; pointer-events:none; }
  .endpoint-grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(100%,300px),1fr)); gap:10px; } .empty { padding:24px 0; }
  .configured-card { border:1px dashed var(--border); border-radius:12px; padding:16px 18px; background:var(--card); display:flex; flex-direction:column; justify-content:space-between; gap:12px; min-width:0; }
  .configured-head { display:flex; align-items:center; justify-content:space-between; gap:10px; }
  .configured-identity { display:flex; align-items:center; gap:10px; min-width:0; }
  .configured-icon { padding:8px; border-radius:9px; background:var(--muted); color:var(--muted-foreground); display:flex; }
  .configured-card h3 { font-size:14px; font-weight:600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .configured-proto { font-size:11px; color:var(--muted-foreground); }
  .configured-note { margin:0; font-size:12px; color:var(--muted-foreground); line-height:1.5; }
  .configured-options { position:relative; }
  .configured-options summary { display:flex; padding:4px; list-style:none; cursor:pointer; color:var(--muted-foreground); border-radius:6px; }
  .configured-options summary::-webkit-details-marker { display:none; }
  .configured-options summary:hover { background:var(--muted); }
  .configured-menu { position:absolute; right:0; top:30px; z-index:20; min-width:136px; display:flex; flex-direction:column; padding:5px; gap:2px; background:var(--popover); border:1px solid var(--border); border-radius:9px; box-shadow:0 6px 20px #0002; }
  .configured-menu :global(button) { justify-content:flex-start; gap:8px; }
  .panel-error-banner { display:flex; align-items:center; justify-content:space-between; gap:10px; margin-bottom:10px; padding:8px 10px; border:1px solid color-mix(in srgb,var(--destructive) 28%,transparent); border-radius:8px; background:color-mix(in srgb,var(--destructive) 6%,transparent); color:var(--destructive); font-size:12px; }
  .empty-error { display:flex; flex-direction:column; align-items:center; gap:8px; padding:24px 0; }
  .empty-error .empty { padding:0; }
</style>
