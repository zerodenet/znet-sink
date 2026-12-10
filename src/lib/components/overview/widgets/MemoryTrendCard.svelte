<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
  import { buildSparklinePaths } from '$lib/features/overview-widgets/metrics';
  import type { DeviceLoadSamplePoint } from '$lib/features/observations/runtime-signals.svelte';

  let {
    supported,
    ready,
    history,
    onOpenHost,
  }: {
    supported: boolean;
    ready: boolean;
    history: readonly DeviceLoadSamplePoint[];
    onOpenHost?: () => void;
  } = $props();

  const CHART_W = 240;
  const CHART_H = 68;

  function formatBinaryMem(bytes: number | null | undefined): string {
    if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return '—';
    const mib = bytes / (1024 * 1024);
    if (mib >= 1024) return `${(mib / 1024).toFixed(2)} GiB`;
    if (mib >= 1) return `${mib.toFixed(mib >= 100 ? 0 : 1)} MiB`;
    const kib = bytes / 1024;
    return kib >= 1 ? `${kib.toFixed(0)} KiB` : `${Math.round(bytes)} B`;
  }

  const latest = $derived(history.length > 0 ? history[history.length - 1] : null);
  const rssSeries = $derived(history.map((p) => p.rssBytes));
  const cgroupSeries = $derived(history.map((p) => p.cgroupBytes));
  const hasCgroup = $derived(cgroupSeries.some((v) => v != null && v > 0));
  const rssPaths = $derived(buildSparklinePaths(rssSeries, CHART_W, CHART_H, 6));
  const cgroupPaths = $derived(hasCgroup ? buildSparklinePaths(cgroupSeries, CHART_W, CHART_H, 6) : { line: '', area: '', max: 0 });
</script>

<section class="memory-card" aria-label="内存与进程趋势">
  <header class="card-head">
    <span class="card-title">内存与进程趋势</span>
    {#if onOpenHost && supported && ready}
      <button data-slot="surface-button" type="button" class="card-action" onclick={onOpenHost}>
        查看详情<ChevronRight size={12} />
      </button>
    {/if}
  </header>

  {#if !supported}
    <div class="card-empty">当前内核未声明宿主机负载能力（device_load_v1）</div>
  {:else if !ready || !latest}
    <div class="card-empty">等待内核负载采样</div>
  {:else}
    <div class="legend-row">
      <span class="legend-item">
        <span class="dot rss"></span>内核 RSS <strong>{formatBinaryMem(latest.rssBytes)}</strong>
      </span>
      {#if hasCgroup}
        <span class="legend-item">
          <span class="dot cgroup"></span>cgroup <strong>{formatBinaryMem(latest.cgroupBytes)}</strong>
        </span>
      {:else if latest.memoryUsedBytes != null && latest.memoryTotalBytes != null}
        <span class="legend-item">
          <span class="dot sys"></span>系统 <strong>{formatBinaryMem(latest.memoryUsedBytes)}</strong> / {formatBinaryMem(latest.memoryTotalBytes)}
        </span>
      {/if}
    </div>

    <div class="chart-wrap">
      <svg viewBox={`0 0 ${CHART_W} ${CHART_H}`} class="mem-svg" preserveAspectRatio="none" aria-hidden="true">
        <line x1="0" y1={CHART_H * 0.5} x2={CHART_W} y2={CHART_H * 0.5} class="grid-line" vector-effect="non-scaling-stroke" />
        {#if cgroupPaths.area}<path d={cgroupPaths.area} class="area cgroup" />{/if}
        {#if cgroupPaths.line}<path d={cgroupPaths.line} class="line cgroup" vector-effect="non-scaling-stroke" />{/if}
        {#if rssPaths.area}<path d={rssPaths.area} class="area rss" />{/if}
        {#if rssPaths.line}<path d={rssPaths.line} class="line rss" vector-effect="non-scaling-stroke" />{/if}
      </svg>
    </div>
  {/if}

  <footer class="card-caption">最近 {history.length} 次采样 · 二进制内存单位（MiB / GiB）</footer>
</section>

<style>
  .memory-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
    padding: 12px 14px;
    border-radius: 10px;
    background: var(--card);
    border: 1px solid var(--border);
  }
  .card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .card-title {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
  }
  .card-action {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    font-size: 11px;
    color: var(--muted-foreground);
    padding: 2px 6px;
    border-radius: 5px;
    cursor: pointer;
    transition: background 0.12s ease, color 0.12s ease;
  }
  .card-action:hover {
    background: var(--muted);
    color: var(--foreground);
  }
  .card-empty {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 92px;
    font-size: 11.5px;
    color: var(--muted-foreground);
    text-align: center;
  }
  .legend-row {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    font-size: 11px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }
  .legend-item {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .legend-item strong {
    color: var(--foreground);
    font-weight: 600;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }
  .dot.rss { background: var(--traffic-down, #087E8B); }
  .dot.cgroup { background: var(--traffic-up, #6553B8); }
  .dot.sys { background: var(--primary, #4358D6); }
  .chart-wrap {
    flex: 1;
    min-height: 68px;
  }
  .mem-svg {
    width: 100%;
    height: 68px;
    display: block;
  }
  .grid-line {
    stroke: var(--border);
    stroke-width: 1;
    stroke-dasharray: 3 3;
  }
  .line {
    fill: none;
    stroke-width: 1.75;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .line.rss { stroke: var(--traffic-down, #087E8B); }
  .line.cgroup { stroke: var(--traffic-up, #6553B8); }
  .area.rss { fill: color-mix(in srgb, var(--traffic-down, #087E8B) 14%, transparent); }
  .area.cgroup { fill: color-mix(in srgb, var(--traffic-up, #6553B8) 12%, transparent); }
  .card-caption {
    font-size: 10.5px;
    color: var(--muted-foreground);
    border-top: 1px solid var(--border);
    padding-top: 6px;
  }
</style>
