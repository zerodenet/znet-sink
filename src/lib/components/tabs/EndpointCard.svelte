<script lang="ts">
  import { onDestroy } from 'svelte';
  import { endpointTrafficTarget, endpointTrafficUnavailableReason, matchesEndpointTrafficTarget, type EndpointTrafficVisit } from '$lib/features/endpoints/traffic-navigation';
  import { Network, MoreHorizontal, LoaderCircle, RotateCw, Info, ArrowDownToLine, ArrowUpFromLine, Cable, Boxes, Route, Pin, AlertTriangle, MapPin, Pencil, Trash2, Globe } from '@lucide/svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import EndpointObservationView from './EndpointObservationView.svelte';
  import EndpointDetailsView from './EndpointDetailsView.svelte';
  import EndpointPolicyView from './EndpointPolicyView.svelte';
  import type { EndpointPolicySummary } from '$lib/features/endpoints/library';
  import TrafficMiniChart from './TrafficMiniChart.svelte';
  import TrafficScopeDetails from './TrafficScopeDetails.svelte';
  import type { Observation } from '$lib/features/traffic/history';
  import EndpointTrafficChart from './EndpointTrafficChart.svelte';
  import { store } from '$lib/services/store.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Tooltip from '$lib/components/ui/tooltip';
  import { getAppErrorMessage } from '$lib/services/core';
  import * as Dialog from '$lib/components/ui/dialog';
  import { directionLabel, endpointRecoverySummary, endpointStateLabel, operationReason, directionRequiresRestart, sourceRestoreReason, restorationUnresolved } from '$lib/features/endpoints/policy';
  import type { EndpointTraffic } from '$lib/features/endpoints/traffic';
  import type { EndpointAction, EndpointCatalog, EndpointDetails, NetworkEndpoint, RestorationPlan, RestorationReceipt, RestoreMode } from '$lib/features/endpoints/types';
  let { endpoint, catalog, disabled, onAction, onInspect, details = null, detailsError = null, inspecting = false, traffic, observation, observationAvailable = false, observationStale = false, pending = false, stale = false, onPreviewRestoration, onApplyRestoration, onReconcileRestoration, restoration = null, onTraffic, clientBinding, verifyCurrent, onUserInteraction, onEditLocal, onDeleteLocal, localManagementDisabled = false, policySummary = null }: {
    verifyCurrent?: () => Promise<boolean>; onUserInteraction?: () => void;
    onTraffic?: (visit: EndpointTrafficVisit) => void; clientBinding?: string;
    endpoint: NetworkEndpoint; catalog: EndpointCatalog; disabled: boolean; details?: EndpointDetails | null; inspecting?: boolean;
    observation?: Observation; observationAvailable?: boolean; observationStale?: boolean;
    traffic?: EndpointTraffic; pending?: boolean; stale?: boolean;
    detailsError?: unknown;
    onAction: (endpoint: NetworkEndpoint, action: EndpointAction) => void;
    onInspect: (endpoint: NetworkEndpoint) => void;
    onPreviewRestoration?: (endpoint:NetworkEndpoint)=>Promise<RestorationPlan|null>;
    onApplyRestoration?: (plan:RestorationPlan,mode:RestoreMode)=>Promise<void>;
    onReconcileRestoration?: ()=>Promise<void>;
    restoration?: RestorationReceipt|null;
    onEditLocal?: () => void;
    onDeleteLocal?: () => void;
    localManagementDisabled?: boolean;
    policySummary?: EndpointPolicySummary | null;
  } = $props();
  let menuOpen = $state(false);
  let menuElement: HTMLDetailsElement | undefined = $state();
  $effect(() => {
    if (!menuOpen) return;
    onUserInteraction?.();
    const outside = (event: MouseEvent) => { if (event.target instanceof Node && !menuElement?.contains(event.target)) menuOpen = false; };
    const escape = (event: KeyboardEvent) => { if (event.key === 'Escape') menuOpen = false; };
    window.addEventListener('click', outside);
    window.addEventListener('keydown', escape);
    return () => { window.removeEventListener('click', outside); window.removeEventListener('keydown', escape); };
  });
  let detailOpen = $state(false);
  let alive = $state(true);
  let returnError = $state<string | null>(null);
  onDestroy(() => { alive = false; });
  function openStatistics() {
    const target = endpointTrafficTarget(catalog.profileId, endpoint);
    if (!target || !onTraffic) return;
    const binding = clientBinding;
    const mode = detailMode;
    // Portal content must close before the underlying route is hidden.
    detailOpen = false; menuOpen = false; returnError = null;
    const isCurrent = () => alive && !stale && binding !== undefined && binding === clientBinding && matchesEndpointTrafficTarget(target, catalog.profileId, endpoint);
    onTraffic({ target, isCurrent, verifyCurrent: async () => { if (!verifyCurrent) return false; const verified = await verifyCurrent(); return verified && isCurrent(); }, restore: () => {
      if (!alive) return;
      if (!isCurrent()) { returnError = '原端点已变化或目录尚未确认，未恢复旧详情；请刷新后重新选择。'; return; }
      showDetail(mode);
    } });
  }
  let detailMode = $state<'protocol' | 'observation' | 'policy'>('protocol');
  const policyEntryLabel = $derived.by(() => {
    if (!policySummary) return null;
    const hasCapture = policySummary.captureCidrs.length > 0;
    const hasDns = policySummary.dnsServers.length > 0 || policySummary.dnsDomains.length > 0;
    if (hasCapture && hasDns) return '策略 · DNS';
    if (hasDns) return 'DNS';
    if (hasCapture) return '接管策略';
    return null;
  });
  const statisticsReason = $derived(endpointTrafficUnavailableReason(endpoint, stale, clientBinding));
  const stateAction = $derived<EndpointAction>({ operation: 'set_state', enabled: !endpoint.enabled });
  function directionAction(direction: 'inbound' | 'outbound'): EndpointAction {
    return { operation: 'set_directions', directions: { ...endpoint.allowed, [direction]: !endpoint.allowed[direction] } };
  }
  function directionHint(direction: 'inbound' | 'outbound'): string {
    const action = directionAction(direction);
    if (action.operation !== 'set_directions') return '';
    return directionRequiresRestart(catalog, endpoint, action.directions)
      ? '切换会重启此端点并断开现有连接'
      : '点击后直接生效并自动保留';
  }
  const inboundReason = $derived(operationReason(catalog, endpoint, directionAction('inbound')));
  const outboundReason = $derived(operationReason(catalog, endpoint, directionAction('outbound')));
  const stateReason = $derived(operationReason(catalog, endpoint, stateAction));
  const restoreReason = $derived(operationReason(catalog, endpoint, { operation: 'clear_overrides' }));
  const sourceReason=$derived(sourceRestoreReason(catalog,endpoint));
  let sourcePlan=$state.raw<RestorationPlan|null>(null);
  let sourceOpen=$state(false);
  let sourcePreviewBusy=$state(false);
  $effect(()=>{if(sourcePlan && (sourcePlan.target.profileId!==catalog.profileId || sourcePlan.target.endpointId!==endpoint.endpoint_id || sourcePlan.target.protocol!==endpoint.protocol || !catalog.restorationTargets?.some(target=>target.bindingId===sourcePlan!.target.bindingId))){sourceOpen=false;sourcePlan=null;}});
  async function previewSource(){
    if(!onPreviewRestoration || sourcePreviewBusy)return;
    menuOpen=false;sourcePreviewBusy=true;
    try{const plan=await onPreviewRestoration(endpoint);if(plan){sourcePlan=plan;sourceOpen=true;}}
    finally{sourcePreviewBusy=false;}
  }
  function restoreSource(mode:RestoreMode){const retained=sourcePlan;sourceOpen=false;sourcePlan=null;if(retained && onApplyRestoration)void onApplyRestoration(retained,mode);}
  let restoreOpen = $state(false);
  let restoreTarget = $state.raw<NetworkEndpoint | null>(null);
  const restartReason = $derived(operationReason(catalog, endpoint, { operation: 'restart' }));
  const runtimeTailscaleAddresses = $derived.by(() => {
    if (endpoint.protocol !== 'tailscale' || !details || typeof details.details !== 'object' || !details.details) {
      return [];
    }
    const raw = (details.details as { self_addresses?: unknown }).self_addresses;
    return Array.isArray(raw)
      ? raw.filter((value): value is string => typeof value === 'string' && value.trim().length > 0).map((value) => value.trim())
      : [];
  });
  const addresses = $derived(
    runtimeTailscaleAddresses.length > 0
      ? runtimeTailscaleAddresses
      : (catalog.configuredAddresses?.[endpoint.endpoint_id] ?? []),
  );
  const recoverySummary = $derived(endpointRecoverySummary(endpoint));
  const isRecovering = $derived(!stale && recoverySummary !== null);
  const isDegraded = $derived(!stale && endpoint.state === 'running' && endpoint.health === 'degraded' && !isRecovering);
  const isRolledBackOperationError = $derived(
    endpoint.state === 'running' &&
      endpoint.health !== 'degraded' &&
      !isRecovering &&
      Boolean(endpoint.last_error?.message && /previous resources restored/i.test(endpoint.last_error.message)),
  );
  // When the kernel explicitly reports `running + healthy` (and not recovering),
  // or only carries a historical rolled-back control-operation notice while the
  // endpoint continues running, do not flash a red error icon on the card.
  // The raw `last_error` remains inspectable in「观测详情」.
  const hasActiveError = $derived(
    Boolean(endpoint.last_error) &&
      !isRolledBackOperationError &&
      (endpoint.state !== 'running' || endpoint.health !== 'healthy' || isRecovering),
  );
  const healthMessage = $derived(
    (hasActiveError ? endpoint.last_error?.message : null) ||
      (isRecovering ? recoverySummary : null) ||
      (endpoint.health === 'degraded'
        ? '端点健康降级，内核未提供具体原因。'
        : hasActiveError
          ? '端点发生错误，内核未提供具体原因。'
          : null),
  );
  const healthSeverity = $derived<'error' | 'warning'>(
    endpoint.state === 'failed' || (hasActiveError && !isDegraded && !isRecovering) ? 'error' : 'warning',
  );
  function count(key: string) { return observationAvailable && observation ? observation.snapshot.activity[key] ?? '—' : endpoint.counters[key] == null ? '—' : String(endpoint.counters[key]); }
  function act(action: EndpointAction) { menuOpen = false; onAction(endpoint, action); }
  function showDetail(mode: 'protocol' | 'observation' | 'policy') {
    onUserInteraction?.();
    menuOpen = false; detailMode = mode; detailOpen = true;
    if (mode === 'protocol') onInspect(endpoint);
  }
  function switchDetailMode(next: string) {
    if (next !== 'protocol' && next !== 'observation' && next !== 'policy') return;
    detailMode = next;
    if (next === 'protocol' && !details && !inspecting && endpoint.supported.operations.includes('details')) {
      onInspect(endpoint);
    }
  }
</script>

<article class="endpoint-card" aria-label={`端点 ${endpoint.tag}`}>
  <header>
    <div class="identity"><div class="endpoint-icon"><Network size={20} /></div><div class="min-w-0"><h3 title={endpoint.tag}>{endpoint.tag}</h3><span class="protocol">{endpoint.protocol}</span></div></div>
    <div class="header-tools">
      {#if pending}<LoaderCircle size={13} class="animate-spin" aria-label="正在应用" />{/if}
      {#if catalog.localOverrideIds.includes(endpoint.endpoint_id)}<span class="temporary" title="当前配置的本地覆盖；重启和订阅更新后保留"><Pin size={12} />本地</span>{/if}
      <button data-slot="surface-button" class="power-switch" role="switch" aria-checked={endpoint.enabled} aria-label={endpoint.enabled ? '停用端点' : '启用端点'} disabled={disabled || !!stateReason} title={stateReason ?? '自动保留到当前配置；停用会结束现有连接'} onclick={() => act(stateAction)}><span></span></button>
      <details class="options" bind:this={menuElement} bind:open={menuOpen}>
        <summary aria-label={`${endpoint.tag} 更多操作`} title="更多操作"><MoreHorizontal size={18} /></summary>
        <div class="option-menu">
          <Button variant="ghost" size="sm" disabled={disabled || !!restartReason} aria-label="重启端点" title={restartReason ?? '重启会结束现有连接'} onclick={() => act({ operation: 'restart' })}><RotateCw size={14} />重启端点</Button>
          <Button variant="ghost" size="sm" disabled={disabled || !!restoreReason} aria-label="清除端点运行覆盖" title={restoreReason ?? '移除运行覆盖，恢复内核当前配置；可能中断连接'} onclick={() => { menuOpen=false; restoreTarget=endpoint; restoreOpen=true; }}><RotateCw size={14} />清除运行覆盖</Button>
          <Button variant="ghost" size="sm" disabled={pending || sourcePreviewBusy || !!sourceReason || !onPreviewRestoration} aria-label="恢复端点来源" title={sourceReason ?? '只移除此端点客户端覆盖，先预览影响'} onclick={previewSource}><RotateCw size={14}/>{sourcePreviewBusy ? '正在预检' : '恢复来源'}</Button>
          {#if restoration && restorationUnresolved(restoration) && onReconcileRestoration}<Button variant="ghost" size="sm" disabled={pending} onclick={()=>onReconcileRestoration?.()}>核对原恢复操作</Button>{/if}
          {#if onTraffic}<Button variant="ghost" size="sm" disabled={!!statisticsReason} title={statisticsReason ?? '查看真实登记的统计范围'} onclick={()=>{detailMode="observation";openStatistics();}}>流量统计</Button>{/if}
          <div class="menu-divider"></div>
          <Button variant="ghost" size="sm" disabled={disabled || inspecting || !endpoint.supported.operations.includes('details')} aria-label="协议详情" onclick={() => showDetail('protocol')}><Network size={14} />协议详情</Button>
          <Button variant="ghost" size="sm" aria-label="观测详情" onclick={() => showDetail('observation')}><Info size={14} />观测详情</Button>
          <Button variant="ghost" size="sm" aria-label="策略与 DNS" onclick={() => showDetail('policy')}><Globe size={14} />策略与 DNS</Button>
          {#if onEditLocal || onDeleteLocal}
            <div class="menu-divider"></div>
            {#if onEditLocal}
              <Button variant="ghost" size="sm" disabled={localManagementDisabled} aria-label="编辑本地端点" onclick={() => { menuOpen = false; onEditLocal(); }}><Pencil size={14} />编辑本地端点</Button>
            {/if}
            {#if onDeleteLocal}
              <Button variant="ghost" size="sm" disabled={localManagementDisabled} aria-label="删除本地端点" onclick={() => { menuOpen = false; onDeleteLocal(); }}><Trash2 size={14} />删除本地端点</Button>
            {/if}
          {/if}
        </div>
      </details>
    </div>
  </header>
  <div class="local-addresses">{#if addresses.length}<MapPin size={12}/><span aria-label="本机隧道 IP" title={`本机隧道 IP（${stale ? '上次观测' : endpoint.protocol === 'tailscale' ? 'Tailnet 分配地址' : '当前配置值'}）：${addresses.join(' · ')}`}>{addresses.join(' · ')}</span>{/if}</div>
  <div class="status-row">
    <span class="status" class:running={endpoint.state === 'running' && !stale && !isRecovering && !isDegraded} class:recovering={isRecovering || isDegraded} class:failed={endpoint.state === 'failed'}><i></i>{endpoint.state === 'running' && stale ? '运行中 · 状态待同步' : endpointStateLabel(endpoint)}</span>
    <span class="health-indicator">
      {#if healthMessage}
        {#if hasActiveError}<span role="alert" class="sr-only">{healthMessage}</span>{/if}
        <Tooltip.Provider delayDuration={200}>
          <Tooltip.Root>
            <Tooltip.Trigger>
              {#snippet child({ props })}
                <Button {...props} variant="ghost" size="icon-xs" aria-label={`${endpoint.tag} 端点告警`}>
                  <AlertTriangle class={healthSeverity === 'error' ? 'text-destructive' : 'text-amber-500'} aria-hidden="true" />
                </Button>
              {/snippet}
            </Tooltip.Trigger>
            <Tooltip.Content>{healthMessage}</Tooltip.Content>
          </Tooltip.Root>
        </Tooltip.Provider>
      {/if}
    </span>
    <span class="effective" title="内核实际生效方向">{directionLabel(endpoint.effective)}</span>
  </div>
  <div class="traffic-slot">
  {#if observationAvailable}
    <p class="observation-source">{#if observation?.snapshot.scope.kind === 'outbound' || observation?.snapshot.scope.kind === 'inbound'}<span title={`内核声明的${observation.snapshot.scope.kind === 'outbound' ? '出站' : '入站'} ${observation.snapshot.scope.tag} 统计；Inner 为内层流量，与 Flow、Outer 分开计量`}>{observation.snapshot.scope.kind === 'outbound' ? '出站' : '入站'} · Inner</span>{:else if !observation}暂无端点统计快照{/if}</p>
    <TrafficMiniChart {observation} plane="inner" stale={stale || observationStale}/>
  {:else}<EndpointTrafficChart {traffic} {stale} />{/if}
  </div>
  <div class="connections" aria-label="活动连接">
    <span title="当前活动 TCP 流；不统计 Peer、握手或保活包"><Cable size={13} /><span class="sr-only">流 </span><span class="activity-count">{count('active_stream_flows')}</span></span>
    <span title="当前活动 UDP 流；不统计 WireGuard 外层 UDP 套接字"><Boxes size={13} /><span class="sr-only">数据报 </span><span class="activity-count">{count('active_datagram_flows')}</span></span>
    <span title="当前活动 Packet 路由；— 表示未提供计数，各类计数不合并"><Route size={13} /><span class="sr-only">Packet </span><span class="activity-count">{count('active_packet_routes')}</span></span>
  </div>
  {#if returnError}<p class="save-note failed" role="status">{returnError}</p>{/if}
  <footer>
    <div class="directions" aria-label="端点方向">
      <button data-slot="surface-button" role="checkbox" aria-checked={endpoint.allowed.inbound} class:active={endpoint.allowed.inbound} aria-label={`${endpoint.tag} 允许入站`} title={inboundReason ?? directionHint('inbound')} disabled={!endpoint.supported.directions.inbound || disabled || !!inboundReason} onclick={() => act(directionAction('inbound'))}><ArrowDownToLine size={14} />入站</button>
      <button data-slot="surface-button" role="checkbox" aria-checked={endpoint.allowed.outbound} class:active={endpoint.allowed.outbound} aria-label={`${endpoint.tag} 允许出站`} title={outboundReason ?? directionHint('outbound')} disabled={!endpoint.supported.directions.outbound || disabled || !!outboundReason} onclick={() => act(directionAction('outbound'))}><ArrowUpFromLine size={14} />出站</button>
    </div>
    {#if policyEntryLabel}
      <Button variant="ghost" size="xs" class="policy-entry" aria-label={`${endpoint.tag} 策略与 DNS`} title="查看此端点的接管网段、路由联动与 DNS 分流" onclick={() => showDetail('policy')}>
        <Globe size={12} aria-hidden="true" />
        <span>{policyEntryLabel}</span>
      </Button>
    {/if}
  </footer>
</article>

<Dialog.Root bind:open={detailOpen}>
  <Dialog.Content class="sm:max-w-[640px]">
    <Dialog.Header>
      <div class="detail-header-row">
        <div>
          <Dialog.Title>{endpoint.tag} · {detailMode === 'protocol' ? '协议详情' : detailMode === 'observation' ? '观测详情' : '策略与 DNS'}</Dialog.Title>
          <Dialog.Description>{endpoint.protocol}</Dialog.Description>
        </div>
        <div class="detail-header-controls">
          {#if detailMode === 'protocol' && endpoint.supported.operations.includes('details')}
            <Button
              variant="ghost"
              size="icon-xs"
              disabled={disabled || inspecting}
              aria-label="刷新协议详情"
              title="刷新实时握手与路径状态"
              onclick={() => onInspect(endpoint)}
            >
              <RotateCw size={13} class={inspecting ? 'animate-spin' : ''} />
            </Button>
          {/if}
          <SegmentedControl.Root value={detailMode} onValueChange={switchDetailMode} aria-label="端点详情视图">
            <SegmentedControl.Item value="protocol" disabled={disabled || !endpoint.supported.operations.includes('details')}>协议</SegmentedControl.Item>
            <SegmentedControl.Item value="observation">观测</SegmentedControl.Item>
            <SegmentedControl.Item value="policy">策略与 DNS</SegmentedControl.Item>
          </SegmentedControl.Root>
        </div>
      </div>
    </Dialog.Header>
    <Dialog.Body class="endpoint-details-body">
      {#if detailMode === 'protocol'}
        <section aria-label="端点协议详情">{#if details}<EndpointDetailsView snapshot={details} />{:else if detailsError}<p class="save-note failed" role="alert">{getAppErrorMessage(detailsError,'协议详情刷新失败')} 旧详情已隐藏，请重试。</p>{:else}<p class="save-note">{inspecting ? '正在读取…' : '暂无详情'}</p>{/if}</section>
      {:else if detailMode === 'policy'}
        <EndpointPolicyView endpointTag={endpoint.tag} {policySummary} {onEditLocal} onClose={() => { detailOpen = false; }} />
      {:else}
        {#if observationAvailable}{#if observation}<TrafficScopeDetails {observation} stale={stale || observationStale}/>{:else}<p class="save-note">此端点暂无统计快照</p>{/if}{:else}<EndpointObservationView {endpoint} />{/if}
      {/if}
      {#if detailMode !== 'policy' && onTraffic && statisticsReason}<p class="save-note" role="status">{statisticsReason}</p>{/if}
    </Dialog.Body>
    {#if detailMode !== 'policy' && onTraffic}<Dialog.Footer><Button disabled={!!statisticsReason} title={statisticsReason ?? '查看真实登记的统计范围'} onclick={openStatistics}>查看此端点统计</Button></Dialog.Footer>{/if}
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={restoreOpen}><Dialog.Content><Dialog.Header><Dialog.Title>清除端点运行覆盖？</Dialog.Title><Dialog.Description>移除 {restoreTarget?.tag} 的运行覆盖并核对内核结果。可能中断连接；来源配置保持。</Dialog.Description></Dialog.Header><Dialog.Footer><Button variant="outline" onclick={() => restoreOpen=false}>取消</Button><Button onclick={() => { restoreOpen=false; if (restoreTarget) onAction(restoreTarget, { operation: 'clear_overrides' }); }}>确认恢复</Button></Dialog.Footer></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={sourceOpen}><Dialog.Content><Dialog.Header><Dialog.Title>恢复端点来源？</Dialog.Title><Dialog.Description>{sourcePlan?.target.tag} · 当前配置 {sourcePlan?.target.profileId}</Dialog.Description></Dialog.Header><Dialog.Body><p class="save-note">{sourcePlan?.impact}</p><p class="save-note">将移除：{sourcePlan?.removedFields.join('、') || '已保存的待应用恢复意图'}。来源配置保持，其他端点和 DNS 覆盖保留。</p>{#if !sourcePlan?.runtimeAvailable}<p class="save-note">运行态或可信回执未就绪，可以保存待应用；不会显示端点运行恢复成功。</p>{/if}</Dialog.Body><Dialog.Footer><Button variant="outline" onclick={()=>sourceOpen=false}>继续保留</Button><Button variant="outline" onclick={()=>restoreSource('save_pending')}>仅保存，待应用</Button><Button disabled={!sourcePlan?.runtimeAvailable} onclick={()=>restoreSource('apply_runtime')}>应用并核对</Button></Dialog.Footer></Dialog.Content></Dialog.Root>

<style>
  .endpoint-card { border:1px solid var(--border); border-radius:12px; padding:18px; background:var(--card); min-width:0; }
  header,.identity,.header-tools,.status-row,.status,.connections,.connections>span,footer,.directions,.directions>button,.temporary { display:flex; align-items:center; }
  header { justify-content:space-between; gap:12px; } .identity { gap:10px; min-width:0; } .endpoint-icon { padding:9px; border-radius:10px; background:var(--muted); color:var(--muted-foreground); }
  h3 { font-size:14px; font-weight:600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; } .protocol { font-size:11px; color:var(--muted-foreground); } .header-tools { gap:10px; }
  .power-switch { width:32px; height:18px; border-radius:12px; background:var(--input); border:1px solid var(--border); padding:2px; flex-shrink:0; cursor:pointer; }
  .power-switch>span { display:block; width:12px; height:12px; border-radius:50%; background:white; box-shadow:0 1px 2px #0002; transition:transform .15s; }
  .power-switch[aria-checked=true] { background:var(--success,#16a34a); } .power-switch[aria-checked=true]>span { transform:translateX(14px); } .power-switch:disabled { opacity:.45; cursor:default; }
  .power-switch:focus-visible,summary:focus-visible { outline:2px solid var(--ring); outline-offset:3px; } .temporary { gap:3px; font-size:10px; color:var(--muted-foreground); white-space:nowrap; }
  .status-row { gap:8px; margin-top:14px; font-size:11px; color:var(--muted-foreground); } .status { gap:5px; } .status i { width:6px; height:6px; border-radius:50%; background:var(--muted-foreground); } .running i { background:var(--success,#16a34a); } .recovering i { background:var(--warning,#d97706); } .failed i { background:var(--destructive); } .effective { margin-left:auto; }
  .connections { gap:16px; font-size:11px; color:var(--muted-foreground); margin:1px 0 14px; } .connections>span { gap:5px; font-variant-numeric:tabular-nums; }
  .activity-count { display:inline-block; min-width:3ch; text-align:right; }
  .local-addresses { display:flex; align-items:center; gap:5px; margin-top:10px; height:17px; color:var(--muted-foreground); font-size:11px; }
  .local-addresses :global(svg) { flex-shrink:0; }
  .local-addresses>span { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-family:var(--font-mono); user-select:text; }
  .observation-source { height:16px; font-size:10px; color:var(--muted-foreground); margin-top:8px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .traffic-slot { height:140px; display:flex; flex-direction:column; justify-content:center; }
  .health-indicator { display:inline-flex; width:26px; height:26px; flex-shrink:0; align-items:center; }
  :global(.endpoint-details-body) { height:min(440px,60vh); flex-shrink:0; }
  footer { border-top:1px solid var(--border); padding-top:12px; justify-content:space-between; gap:10px; } .directions { gap:6px; } .directions>button { position:relative; gap:5px; padding:5px 9px; border-radius:6px; border:1px solid transparent; font-size:11px; font-weight:500; color:var(--muted-foreground); cursor:pointer; background:var(--muted); transition:background .12s ease, border-color .12s ease, color .12s ease; }
  :global(.policy-entry) { gap:4px; color:var(--muted-foreground); font-size:11px; }
  .detail-header-row { display:flex; align-items:flex-start; justify-content:space-between; gap:12px; flex-wrap:wrap; padding-right:24px; }
  .detail-header-controls { display:flex; align-items:center; gap:6px; }
  .directions>button.active { color:var(--accent-foreground); background:var(--accent); border-color:color-mix(in srgb,var(--ring) 28%,transparent); } .directions>button:focus-visible { outline:2px solid var(--ring); } .directions>button:disabled { opacity:.45; cursor:default; }
  .options { position:relative; } summary { display:flex; padding:4px; list-style:none; cursor:pointer; color:var(--muted-foreground); border-radius:6px; } summary::-webkit-details-marker { display:none; } summary:hover { background:var(--muted); }
  .option-menu { position:absolute; right:0; top:30px; z-index:20; min-width:165px; display:flex; flex-direction:column; padding:5px; gap:2px; background:var(--popover); border:1px solid var(--border); border-radius:9px; box-shadow:0 6px 20px #0002; }
  .option-menu :global(button) { justify-content:flex-start; gap:8px; } .menu-divider { border-top:1px solid var(--border); margin:3px; }
  .save-note { font-size:12px; line-height:1.6; color:var(--muted-foreground); margin-top:12px; }
  .save-note.failed { color:var(--destructive); }
</style>
