<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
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

  const uid = $props.id();
  const CHART_W = 240;
  const CHART_H = 62;
  const PAD_X = 2;
  const PAD_TOP = 6;
  const PAD_BOTTOM = 4;
  const PLOT_H = CHART_H - PAD_TOP - PAD_BOTTOM;
  const MIB = 1024 * 1024;
  const CEILING_STEPS_MIB = [
    4, 8, 16, 24, 32, 48, 64, 96, 128, 160, 200, 256, 320, 384, 512, 768, 1024, 1536, 2048, 3072, 4096,
  ];

  function formatBinaryMem(bytes: number | null | undefined): string {
    if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return '—';
    const mib = bytes / MIB;
    if (mib >= 1024) return `${(mib / 1024).toFixed(mib >= 1024 * 10 ? 1 : 2)} GiB`;
    if (mib >= 1) return `${mib.toFixed(mib >= 100 ? 0 : 1)} MiB`;
    const kib = bytes / 1024;
    return kib >= 1 ? `${kib.toFixed(0)} KiB` : `${Math.round(bytes)} B`;
  }

  function niceBinaryCeiling(peakBytes: number): number {
    if (!Number.isFinite(peakBytes) || peakBytes <= 0) return 64 * MIB;
    // Leave ~35% vertical headroom so steady kernel RSS sits cleanly in the
    // upper-middle band instead of flattening against the top border.
    const targetMib = (peakBytes * 1.35) / MIB;
    for (const step of CEILING_STEPS_MIB) {
      if (targetMib <= step) return step * MIB;
    }
    const gib = Math.ceil(targetMib / 1024);
    return gib * 1024 * MIB;
  }

  function buildScaledPaths(
    values: readonly (number | null | undefined)[],
    scaleMax: number,
  ): { line: string; area: string; lastPoint: { x: number; y: number } | null } {
    if (scaleMax <= 0 || values.length === 0) return { line: '', area: '', lastPoint: null };
    const usableW = Math.max(1, CHART_W - PAD_X * 2);
    const stepX = values.length > 1 ? usableW / (values.length - 1) : 0;
    const baselineY = CHART_H - PAD_BOTTOM;

    const segments: { x: number; y: number }[][] = [];
    let current: { x: number; y: number }[] = [];
    let lastPoint: { x: number; y: number } | null = null;

    for (let i = 0; i < values.length; i += 1) {
      const val = values[i];
      if (typeof val === 'number' && Number.isFinite(val) && val >= 0) {
        const x = values.length > 1 ? PAD_X + i * stepX : CHART_W - PAD_X;
        const ratio = Math.max(0, Math.min(1, val / scaleMax));
        const y = PAD_TOP + PLOT_H * (1 - ratio);
        const pt = { x, y };
        current.push(pt);
        lastPoint = pt;
      } else if (current.length > 0) {
        segments.push(current);
        current = [];
      }
    }
    if (current.length > 0) segments.push(current);

    const lineParts: string[] = [];
    const areaParts: string[] = [];
    for (const seg of segments) {
      if (seg.length < 2) continue;
      const path = seg
        .map((pt, idx) => `${idx === 0 ? 'M' : 'L'} ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`)
        .join(' ');
      lineParts.push(path);
      const firstX = seg[0].x.toFixed(1);
      const lastX = seg[seg.length - 1].x.toFixed(1);
      areaParts.push(`${path} L ${lastX} ${baselineY.toFixed(1)} L ${firstX} ${baselineY.toFixed(1)} Z`);
    }

    return { line: lineParts.join(' '), area: areaParts.join(' '), lastPoint };
  }

  const latest = $derived(history.length > 0 ? history[history.length - 1] : null);
  const rssSeries = $derived(history.map((p) => p.rssBytes));
  const cgroupSeries = $derived(history.map((p) => p.cgroupBytes));
  const hasCgroup = $derived(cgroupSeries.some((v) => v != null && v > 0));

  const rssStats = $derived.by(() => {
    const finite = rssSeries.filter((v): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0);
    if (finite.length === 0) return { min: 0, max: 0, count: 0 };
    return { min: Math.min(...finite), max: Math.max(...finite), count: finite.length };
  });

  const cgroupPeak = $derived.by(() => {
    if (!hasCgroup) return 0;
    const finite = cgroupSeries.filter((v): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0);
    return finite.length > 0 ? Math.max(...finite) : 0;
  });

  // Share one calibrated ceiling across RSS and cgroup so both curves remain
  // directly comparable on the same axis.
  const scaleMax = $derived(niceBinaryCeiling(Math.max(rssStats.max, cgroupPeak)));
  const rssPaths = $derived(buildScaledPaths(rssSeries, scaleMax));
  const cgroupPaths = $derived(
    hasCgroup ? buildScaledPaths(cgroupSeries, scaleMax) : { line: '', area: '', lastPoint: null },
  );
  const showPeakHint = $derived(rssStats.count >= 2 && rssStats.max - rssStats.min >= 2 * MIB);

  const sysMem = $derived.by(() => {
    if (hasCgroup || !latest) return null;
    const used = latest.memoryUsedBytes;
    const total = latest.memoryTotalBytes;
    if (used == null || total == null || !Number.isFinite(used) || !Number.isFinite(total) || total <= 0) {
      return null;
    }
    const pct = Math.max(0, Math.min(100, Math.round((used / total) * 100)));
    const tone: 'normal' | 'warn' | 'danger' = pct >= 90 ? 'danger' : pct >= 80 ? 'warn' : 'normal';
    return { used, total, pct, tone };
  });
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
    <div class="metric-row">
      <div class="legend-group">
        <span class="legend-item">
          <span class="dot rss"></span>内核 RSS <strong class="mono">{formatBinaryMem(latest.rssBytes)}</strong>
        </span>
        {#if hasCgroup}
          <span class="legend-item">
            <span class="dot cgroup"></span>cgroup <strong class="mono">{formatBinaryMem(latest.cgroupBytes)}</strong>
          </span>
        {:else if showPeakHint}
          <span class="peak-hint mono">峰值 {formatBinaryMem(rssStats.max)}</span>
        {/if}
      </div>
      <span class="scale-hint mono">上限 {formatBinaryMem(scaleMax)}</span>
    </div>

    <div class="chart-wrap">
      <svg viewBox={`0 0 ${CHART_W} ${CHART_H}`} class="mem-svg" preserveAspectRatio="none" aria-hidden="true">
        <defs>
          <linearGradient id={`rss-grad-${uid}`} x1="0%" y1="0%" x2="0%" y2="100%">
            <stop offset="0%" stop-color="var(--traffic-down, #087E8B)" stop-opacity="0.22" />
            <stop offset="100%" stop-color="var(--traffic-down, #087E8B)" stop-opacity="0.02" />
          </linearGradient>
          <linearGradient id={`cgroup-grad-${uid}`} x1="0%" y1="0%" x2="0%" y2="100%">
            <stop offset="0%" stop-color="var(--traffic-up, #6553B8)" stop-opacity="0.18" />
            <stop offset="100%" stop-color="var(--traffic-up, #6553B8)" stop-opacity="0.02" />
          </linearGradient>
        </defs>

        <line x1="0" y1={PAD_TOP} x2={CHART_W} y2={PAD_TOP} class="grid-line top" vector-effect="non-scaling-stroke" />
        <line x1="0" y1={PAD_TOP + PLOT_H * 0.5} x2={CHART_W} y2={PAD_TOP + PLOT_H * 0.5} class="grid-line mid" vector-effect="non-scaling-stroke" />
        <line x1="0" y1={CHART_H - PAD_BOTTOM} x2={CHART_W} y2={CHART_H - PAD_BOTTOM} class="grid-line base" vector-effect="non-scaling-stroke" />

        {#if cgroupPaths.area}<path d={cgroupPaths.area} fill={`url(#cgroup-grad-${uid})`} />{/if}
        {#if cgroupPaths.line}<path d={cgroupPaths.line} class="line cgroup" vector-effect="non-scaling-stroke" />{/if}
        {#if rssPaths.area}<path d={rssPaths.area} fill={`url(#rss-grad-${uid})`} />{/if}
        {#if rssPaths.line}
          <path d={rssPaths.line} class="line rss" vector-effect="non-scaling-stroke" />
        {:else if rssPaths.lastPoint}
          <line
            x1={PAD_X}
            y1={rssPaths.lastPoint.y}
            x2={CHART_W - PAD_X}
            y2={rssPaths.lastPoint.y}
            class="line rss single-ref"
            vector-effect="non-scaling-stroke"
          />
        {/if}
      </svg>

      {#if rssPaths.lastPoint}
        <span
          class="end-dot rss"
          style={`left: ${(rssPaths.lastPoint.x / CHART_W) * 100}%; top: ${(rssPaths.lastPoint.y / CHART_H) * 100}%;`}
          aria-hidden="true"
        ></span>
      {/if}
      {#if cgroupPaths.lastPoint}
        <span
          class="end-dot cgroup"
          style={`left: ${(cgroupPaths.lastPoint.x / CHART_W) * 100}%; top: ${(cgroupPaths.lastPoint.y / CHART_H) * 100}%;`}
          aria-hidden="true"
        ></span>
      {/if}

      <span class="axis-label mid mono" aria-hidden="true">{formatBinaryMem(scaleMax / 2)}</span>
    </div>

    {#if sysMem}
      <div class="host-mem-block" aria-label="宿主机内存占用">
        <div class="host-mem-head">
          <span class="host-mem-label">宿主机内存</span>
          <span class="host-mem-val mono">
            <strong>{formatBinaryMem(sysMem.used)}</strong> / {formatBinaryMem(sysMem.total)} · {sysMem.pct}%
          </span>
        </div>
        <div class="host-mem-track" role="progressbar" aria-valuenow={sysMem.pct} aria-valuemin={0} aria-valuemax={100} aria-label="宿主机内存使用率">
          <span class="host-mem-fill tone-{sysMem.tone}" style={`width:${Math.max(2, sysMem.pct)}%;`}></span>
        </div>
      </div>
    {/if}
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
  .metric-row {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    font-size: 11px;
    color: var(--muted-foreground);
  }
  .legend-group {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    min-width: 0;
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
  .peak-hint,
  .scale-hint {
    font-size: 10.5px;
    color: var(--muted-foreground);
    opacity: 0.85;
  }
  .mono {
    font-family: var(--font-mono, ui-monospace, SFMono-Regular, monospace);
    font-variant-numeric: tabular-nums;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex-shrink: 0;
  }
  .dot.rss { background: var(--traffic-down, #087E8B); }
  .dot.cgroup { background: var(--traffic-up, #6553B8); }
  .chart-wrap {
    position: relative;
    min-height: 62px;
    flex: 1;
  }
  .mem-svg {
    width: 100%;
    height: 62px;
    display: block;
    overflow: visible;
  }
  .grid-line {
    stroke: var(--border);
    stroke-width: 1;
  }
  .grid-line.top {
    stroke-opacity: 0.55;
  }
  .grid-line.mid {
    stroke-dasharray: 3 3;
    stroke-opacity: 0.75;
  }
  .grid-line.base {
    stroke-opacity: 0.85;
  }
  .line {
    fill: none;
    stroke-width: 1.75;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .line.rss { stroke: var(--traffic-down, #087E8B); }
  .line.rss.single-ref {
    stroke-dasharray: 4 3;
    stroke-opacity: 0.7;
  }
  .line.cgroup { stroke: var(--traffic-up, #6553B8); }
  .end-dot {
    position: absolute;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    border: 1.5px solid var(--card);
    transform: translate(-50%, -50%);
    pointer-events: none;
  }
  .end-dot.rss { background: var(--traffic-down, #087E8B); }
  .end-dot.cgroup { background: var(--traffic-up, #6553B8); }
  .axis-label {
    position: absolute;
    right: 2px;
    font-size: 9.5px;
    line-height: 1;
    color: var(--muted-foreground);
    opacity: 0.72;
    pointer-events: none;
  }
  .axis-label.mid {
    top: calc(50% - 11px);
  }
  .host-mem-block {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-top: 2px;
  }
  .host-mem-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    font-size: 11px;
    color: var(--muted-foreground);
  }
  .host-mem-label {
    flex-shrink: 0;
  }
  .host-mem-val {
    text-align: right;
    white-space: nowrap;
  }
  .host-mem-val strong {
    color: var(--foreground);
    font-weight: 600;
  }
  .host-mem-track {
    height: 5px;
    border-radius: 999px;
    background: var(--muted);
    overflow: hidden;
  }
  .host-mem-fill {
    display: block;
    height: 100%;
    border-radius: 999px;
    transition: width 0.25s ease;
  }
  .host-mem-fill.tone-normal { background: var(--info, #2563EB); }
  .host-mem-fill.tone-warn { background: var(--warning, #B45309); }
  .host-mem-fill.tone-danger { background: var(--destructive, #DC2626); }
  .card-caption {
    font-size: 10.5px;
    color: var(--muted-foreground);
    border-top: 1px solid var(--border);
    padding-top: 6px;
  }
</style>
