<script lang="ts">
  import { Activity, ArrowDown, ArrowUp, Cpu, Link2 } from '@lucide/svelte';
  import FlaggedText from '$lib/components/FlaggedText.svelte';
  import { formatOverviewSpeed } from '$lib/services/overview-traffic';
  import { buildSparklinePaths } from '$lib/features/overview-widgets/metrics';
  import type { OverviewModel } from '../model';
  import type { DeviceLoadSamplePoint } from '$lib/features/observations/runtime-signals.svelte';

  let {
    model,
    speedHistory,
    connectionHistory,
    activeConnections,
    trafficUnavailable,
    trafficStatusLabel = null,
    deviceLoadHistory = [],
    onOpenConnections,
    onOpenPolicies,
    onOpenHost,
  }: {
    model: OverviewModel;
    speedHistory: readonly { up: number; down: number }[];
    connectionHistory: readonly number[];
    activeConnections: number;
    trafficUnavailable: string | null;
    trafficStatusLabel?: string | null;
    deviceLoadHistory?: readonly DeviceLoadSamplePoint[];
    onOpenConnections?: () => void;
    onOpenPolicies?: () => void;
    onOpenHost?: () => void;
  } = $props();

  const SPARK_W = 84;
  const SPARK_H = 24;

  const recentSpeed = $derived(trafficUnavailable ? [] : speedHistory.slice(-40));
  const currentDown = $derived(recentSpeed.length > 0 ? recentSpeed[recentSpeed.length - 1].down : 0);
  const currentUp = $derived(recentSpeed.length > 0 ? recentSpeed[recentSpeed.length - 1].up : 0);
  const downSpark = $derived(buildSparklinePaths(recentSpeed.map((p) => p.down), SPARK_W, SPARK_H));
  const upSpark = $derived(buildSparklinePaths(recentSpeed.map((p) => p.up), SPARK_W, SPARK_H));
  const connSpark = $derived(
    buildSparklinePaths(trafficUnavailable ? [] : connectionHistory.slice(-40), SPARK_W, SPARK_H),
  );
  const cpuSpark = $derived(
    buildSparklinePaths(
      model.hostLoad ? deviceLoadHistory.slice(-40).map((p) => p.cpuPercent) : [],
      SPARK_W,
      SPARK_H,
    ),
  );
  const rssSpark = $derived(
    buildSparklinePaths(
      model.hostLoad ? deviceLoadHistory.slice(-40).map((p) => p.rssBytes) : [],
      SPARK_W,
      SPARK_H,
    ),
  );

  const primaryPolicy = $derived(model.groups[0] ?? null);
  const latencyFailed = $derived(
    model.ready && model.mode !== 'global' && primaryPolicy?.failed === true,
  );
  const latencyValue = $derived(
    !model.ready
      ? '—'
      : model.mode === 'global'
        ? model.globalDelay
        : primaryPolicy?.delay ?? '—',
  );
  const trafficSubLabel = $derived(trafficStatusLabel ?? (trafficUnavailable ? '待采样' : '实时'));
  const latencyDisplay = $derived(
    !model.ready
      ? '—'
      : latencyFailed
        ? '失败'
        : latencyValue !== '—'
          ? latencyValue
          : model.mode === 'direct'
            ? '直连'
            : model.groupsPending
              ? '更新中'
              : '待探测',
  );
  const latencyLabel = $derived(
    !model.ready
      ? '待确认'
      : model.mode === 'global'
        ? model.globalSelection
        : primaryPolicy?.selectionLabel ?? '未配置策略',
  );

  const hasCpuMetric = $derived(model.hostLoad != null && model.hostLoad.cpuLabel !== '—');
  const hostCardTitle = $derived(
    hasCpuMetric
      ? '整机 CPU'
      : model.hostLoad && model.hostLoad.processRssLabel !== '—'
        ? '内核内存'
        : '宿主机负载',
  );
  const hostCardSub = $derived(
    !model.hostLoad
      ? ''
      : hasCpuMetric
        ? model.hostLoad.processRssLabel !== '—'
          ? `内核 ${model.hostLoad.processRssLabel}`
          : model.hostLoad.memoryPct != null
            ? `内存 ${model.hostLoad.memoryPct}%`
            : '宿主机'
        : model.hostLoad.memoryPct != null
          ? `整机内存 ${model.hostLoad.memoryPct}%`
          : '实时',
  );
  const hostCardValue = $derived(
    !model.hostLoad
      ? '—'
      : hasCpuMetric
        ? model.hostLoad.cpuLabel
        : model.hostLoad.processRssLabel !== '—'
          ? model.hostLoad.processRssLabel
          : model.hostLoad.memoryPct != null
            ? `${model.hostLoad.memoryPct}%`
            : '采样中',
  );
  const hostCardSpark = $derived(hasCpuMetric ? cpuSpark : rssSpark);
</script>

<div class="kpi-strip" role="region" aria-label="关键指标速览">
  <div class="kpi-card">
    <div class="kpi-head">
      <span class="kpi-title"><ArrowDown size={12} class="icon-down" />下载</span>
      <span class="kpi-sub">{trafficSubLabel}</span>
    </div>
    <div class="kpi-body">
      <strong class="kpi-val">{trafficUnavailable ? '—' : formatOverviewSpeed(currentDown)}</strong>
      {#if downSpark.line}
        <svg viewBox={`0 0 ${SPARK_W} ${SPARK_H}`} class="spark" preserveAspectRatio="none" aria-hidden="true">
          {#if downSpark.area}<path d={downSpark.area} class="spark-area down" />{/if}
          <path d={downSpark.line} class="spark-line down" vector-effect="non-scaling-stroke" />
        </svg>
      {/if}
    </div>
  </div>

  <div class="kpi-card">
    <div class="kpi-head">
      <span class="kpi-title"><ArrowUp size={12} class="icon-up" />上传</span>
      <span class="kpi-sub">{trafficSubLabel}</span>
    </div>
    <div class="kpi-body">
      <strong class="kpi-val">{trafficUnavailable ? '—' : formatOverviewSpeed(currentUp)}</strong>
      {#if upSpark.line}
        <svg viewBox={`0 0 ${SPARK_W} ${SPARK_H}`} class="spark" preserveAspectRatio="none" aria-hidden="true">
          {#if upSpark.area}<path d={upSpark.area} class="spark-area up" />{/if}
          <path d={upSpark.line} class="spark-line up" vector-effect="non-scaling-stroke" />
        </svg>
      {/if}
    </div>
  </div>

  <button
    data-slot="surface-button"
    type="button"
    class="kpi-card interactive"
    disabled={!onOpenConnections}
    onclick={() => onOpenConnections?.()}
    aria-label="查看活跃连接"
  >
    <div class="kpi-head">
      <span class="kpi-title"><Link2 size={12} />活跃连接</span>
      <span class="kpi-sub">{trafficStatusLabel === '同步中' ? '同步中' : '实时'}</span>
    </div>
    <div class="kpi-body">
      <strong class="kpi-val">{trafficUnavailable ? '—' : activeConnections}</strong>
      {#if connSpark.line}
        <svg viewBox={`0 0 ${SPARK_W} ${SPARK_H}`} class="spark" preserveAspectRatio="none" aria-hidden="true">
          {#if connSpark.area}<path d={connSpark.area} class="spark-area primary" />{/if}
          <path d={connSpark.line} class="spark-line primary" vector-effect="non-scaling-stroke" />
        </svg>
      {/if}
    </div>
  </button>

  <button
    data-slot="surface-button"
    type="button"
    class="kpi-card interactive"
    disabled={!onOpenPolicies}
    onclick={() => onOpenPolicies?.()}
    title={latencyLabel}
    aria-label="查看主出口延迟与策略"
  >
    <div class="kpi-head">
      <span class="kpi-title"><Activity size={12} />出口延迟</span>
      <span class="kpi-badge">{model.mode === 'direct' ? '直连' : model.groups.length > 0 ? `${model.groups.length} 组` : '—'}</span>
    </div>
    <div class="kpi-body">
      <strong class="kpi-val" class:danger={latencyFailed} class:muted-val={latencyDisplay === '待探测' || latencyDisplay === '更新中' || latencyDisplay === '—'}>
        <span class="latency-dot" class:ok={latencyValue !== '—' && !latencyFailed} class:err={latencyFailed}></span>
        {latencyDisplay}
      </strong>
      <span class="kpi-target" title={latencyLabel}><FlaggedText text={latencyLabel} /></span>
    </div>
  </button>

  {#if model.hostLoad}
    <button
      data-slot="surface-button"
      type="button"
      class="kpi-card interactive"
      disabled={!onOpenHost}
      onclick={() => onOpenHost?.()}
      title={`宿主机 CPU ${model.hostLoad.cpuLabel} · 系统内存 ${model.hostLoad.memoryLabel} · 内核 RSS ${model.hostLoad.processRssLabel}`}
      aria-label="查看宿主机与内核资源负载"
    >
      <div class="kpi-head">
        <span class="kpi-title"><Cpu size={12} />{hostCardTitle}</span>
        <span class="kpi-sub truncate" title={hostCardSub}>{hostCardSub}</span>
      </div>
      <div class="kpi-body">
        <strong class="kpi-val">{hostCardValue}</strong>
        {#if hostCardSpark.line}
          <svg viewBox={`0 0 ${SPARK_W} ${SPARK_H}`} class="spark" preserveAspectRatio="none" aria-hidden="true">
            {#if hostCardSpark.area}<path d={hostCardSpark.area} class="spark-area success" />{/if}
            <path d={hostCardSpark.line} class="spark-line success" vector-effect="non-scaling-stroke" />
          </svg>
        {/if}
      </div>
    </button>
  {/if}
</div>

<style>
  .kpi-strip {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(176px, 1fr));
    gap: 10px;
    width: 100%;
    min-width: 0;
  }
  .kpi-card {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    min-width: 0;
    overflow: hidden;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--card);
    border: 1px solid var(--border);
    text-align: left;
    transition: border-color 0.14s ease, background 0.14s ease;
  }
  .kpi-card.interactive:not(:disabled) {
    cursor: pointer;
  }
  .kpi-card.interactive:not(:disabled):hover {
    border-color: color-mix(in srgb, var(--primary) 35%, var(--border));
    background: color-mix(in srgb, var(--muted) 35%, var(--card));
  }
  .kpi-card:focus-visible {
    outline: 2px solid var(--ring);
    outline-offset: 2px;
  }
  .kpi-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    width: 100%;
    min-width: 0;
    overflow: hidden;
  }
  .kpi-title {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
    font-size: 11.5px;
    font-weight: 500;
    color: var(--muted-foreground);
    white-space: nowrap;
  }
  .kpi-title :global(.icon-down) { color: var(--traffic-down, #087E8B); }
  .kpi-title :global(.icon-up) { color: var(--traffic-up, #6553B8); }
  .kpi-sub {
    font-size: 10.5px;
    color: var(--muted-foreground);
    min-width: 0;
    flex-shrink: 1;
    white-space: nowrap;
  }
  .truncate {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .kpi-body {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    min-width: 0;
    overflow: hidden;
  }
  .kpi-val {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    flex-shrink: 0;
    font-size: 15.5px;
    line-height: 1.25;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--foreground);
    white-space: nowrap;
  }
  .kpi-val.danger { color: var(--destructive); }
  .kpi-val.muted-val {
    font-size: 13.5px;
    font-weight: 500;
    color: var(--muted-foreground);
  }
  .kpi-target {
    display: block;
    flex: 1 1 0;
    min-width: 0;
    text-align: right;
    font-size: 11px;
    line-height: 1.3;
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .latency-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--muted-foreground);
    flex-shrink: 0;
  }
  .latency-dot.ok { background: var(--success, #16734E); }
  .latency-dot.err { background: var(--destructive, #B4233B); }
  .kpi-badge {
    flex-shrink: 0;
    font-size: 10px;
    color: var(--muted-foreground);
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--muted);
    white-space: nowrap;
  }
  .spark {
    flex: 1 1 36px;
    max-width: 66px;
    min-width: 28px;
    height: 22px;
    display: block;
    overflow: hidden;
  }
  .spark-line {
    fill: none;
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .spark-line.down { stroke: var(--traffic-down, #087E8B); }
  .spark-line.up { stroke: var(--traffic-up, #6553B8); }
  .spark-line.primary { stroke: #4F65E5; }
  .spark-line.success { stroke: var(--success, #16734E); }
  .spark-area.down { fill: color-mix(in srgb, var(--traffic-down, #087E8B) 14%, transparent); }
  .spark-area.up { fill: color-mix(in srgb, var(--traffic-up, #6553B8) 14%, transparent); }
  .spark-area.primary { fill: color-mix(in srgb, #4F65E5 14%, transparent); }
  .spark-area.success { fill: color-mix(in srgb, var(--success, #16734E) 14%, transparent); }
</style>
