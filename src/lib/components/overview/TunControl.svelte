<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
  import { Switch } from '$lib/components/ui/switch';
  import type { OverviewModel } from '$lib/components/overview/model';

  let { model, onInspect, onToggle, onRecover, canToggle, canRecover = canToggle, switching, stackLabel, stackReady }: { model: OverviewModel; onInspect: () => void; onToggle: (enabled: boolean) => void; onRecover: () => void; canToggle: boolean; canRecover?: boolean; switching: boolean; stackLabel: string; stackReady: boolean } = $props();
  const tun = $derived(model.tunSnapshot);
  const switchOn = $derived(model.tunConfirmed && tun?.enabled === true);
  const needsStart = $derived(model.tunConfirmed && tun?.desiredEnabled && !tun.enabled);
  const hostDnsFailed = $derived(tun?.hostDns?.state === 'error');
  const failed = $derived(needsStart || model.tunConfirmed && ((tun?.enabled && (!tun.healthy || !!model.egress.issue)) || hostDnsFailed));
  const healthy = $derived(model.tunConfirmed && tun?.enabled && tun.healthy && !model.egress.issue && !hostDnsFailed);
</script>

<section class="feature-card" aria-label="TUN 与网络栈">
  <header>
    <span class="feature-label">流量接管 (TUN)</span>
    <div class="feature-header-actions">
      {#if needsStart}
        <button data-slot="surface-button" onclick={() => onToggle(true)} disabled={!canToggle || switching} aria-label="重新开启 TUN">重新开启</button>
      {:else if switchOn}
        <button data-slot="surface-button" onclick={onRecover} disabled={!canRecover || switching} aria-label="立即重试 TUN 网络恢复">{switching ? '处理中…' : '立即重试'}</button>
      {/if}
      <button data-slot="surface-button" onclick={onInspect} aria-label="查看 TUN 接管详情">详情<ChevronRight size={11}/></button>
    </div>
  </header>
  <div class="feature-row">
    <span class="feature-dot" class:healthy class:failed></span>
    <div class="feature-copy"><div class="feature-main"><span class="feature-name">TUN 网卡</span><strong class:danger={failed}>{switching ? '切换中…' : model.tunLabel}</strong></div><span class="feature-meta">{model.tunConfirmed && tun?.enabled ? `${tun.name ?? 'TUN'} · ${tun.autoRoute ? '自动路由' : '手动路由'}` : '接管系统网络流量'}</span></div>
    <Switch bind:checked={() => switchOn, onToggle} disabled={!model.tunConfirmed || !canToggle || switching} aria-label={!model.tunConfirmed ? 'TUN 状态待确认' : switchOn ? '关闭 TUN 并取消自动恢复' : '开启 TUN'} />
  </div>
  <div class="feature-row"><span class="feature-dot" class:healthy={stackReady}></span><span class="feature-name">网络栈状态</span><strong>{stackLabel}</strong></div>
  <div class="egress-summary" class:danger={failed}>{!model.tunConfirmed ? '等待内核确认接管状态' : needsStart ? '已保存开启设置，当前未接管流量' : !tun?.enabled ? 'TUN 未接管流量' : failed ? '出口异常 · 下方可查看原因' : model.egress.summary}</div>
</section>

<style>
  .feature-card { display:flex; flex-direction:column; gap:9px; min-width:0; min-height:96px; padding:12px 14px; background:var(--card); border:1px solid var(--border); border-radius:10px; transition:border-color .15s ease; }
  .feature-card:hover { border-color:color-mix(in srgb,var(--foreground) 14%,var(--border)); }
  header { display:flex; align-items:center; justify-content:space-between; gap:8px; }.feature-label { font-size:12px; font-weight:500; color:var(--muted-foreground); }
  .feature-header-actions { display:flex; align-items:center; gap:6px; }
  header button { display:inline-flex; align-items:center; gap:2px; padding:2px 5px; border-radius:4px; font-size:11px; color:var(--muted-foreground); cursor:pointer; transition:background .12s ease, color .12s ease; }
  header button:hover:not(:disabled) { background:var(--muted); color:var(--foreground); }
  .feature-row { display:flex; align-items:center; gap:7px; min-width:0; }.feature-dot { width:7px; height:7px; flex-shrink:0; border-radius:50%; background:var(--muted-foreground); }.feature-dot.healthy { background:var(--success); }.feature-dot.failed { background:var(--destructive); }
  .feature-copy { min-width:0; flex:1; display:flex; flex-direction:column; gap:2px; }.feature-main { display:flex; align-items:center; flex-wrap:wrap; gap:4px 7px; }.feature-name { width:66px; flex-shrink:0; color:var(--muted-foreground); font-size:11.5px; font-weight:500; }strong { font-size:11.5px; font-weight:600; }
  .feature-meta { color:var(--muted-foreground); font-size:10.5px; font-family:var(--font-mono); }.egress-summary { margin-top:auto; padding-top:8px; border-top:1px solid var(--border); color:var(--muted-foreground); font-size:11.5px; }.danger { color:var(--destructive); }
  button:focus-visible { outline:2px solid var(--ring); outline-offset:3px; }
</style>
