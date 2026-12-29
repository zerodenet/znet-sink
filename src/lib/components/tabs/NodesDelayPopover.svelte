<script lang="ts">
  import { Button } from '$lib/components/ui/button';
  import type { ProxyNode } from '$lib/types/protocol';
  import { gradeDelay, formatProbeTime, parseNodeName } from '$lib/services/node-utils';
  import { meanDelay, buildSparkline } from '$lib/components/tabs/nodes-delay-sparkline.js';

  type DelayEntry = { delay: number; at: number; selectedTag?: string };

  interface Props {
    node: ProxyNode;
    now?: number;
    hist: DelayEntry[];
  }

  let { node, hist, now = Date.now() }: Props = $props();

  type ViewMode = 'chart' | 'list';
  let viewMode = $state<ViewMode>('chart');
  let hoveredIndex = $state<number | null>(null);

  const CHART_WIDTH = 228;
  const CHART_HEIGHT = 56;
  const gradientId = `delay-spark-grad-${Math.random().toString(36).slice(2, 9)}`;

  // The parent re-resolves the live card and its history together.
  const latestEntry = $derived(hist.at(-1));
  const currentDelay = $derived(node.delay);
  const currentAlive = $derived(node.alive);
  const currentProbeAt = $derived(node.lastProbeAt);
  const delayState = $derived(gradeDelay(currentDelay, currentAlive));
  const spark = $derived(buildSparkline(hist, CHART_WIDTH, CHART_HEIGHT));
  const lastProbeLabel = $derived(formatProbeTime(currentProbeAt, now));
  const averageDelay = $derived(meanDelay(hist));
  const averageDelayLabel = $derived(averageDelay === '-' ? '—' : `${averageDelay}ms`);
  const latestTarget = $derived(
    latestEntry?.selectedTag ? parseNodeName(latestEntry.selectedTag) : undefined,
  );
  const aliveCount = $derived(hist.filter((entry) => entry.delay > 0).length);
  const failedCount = $derived(hist.length - aliveCount);

  // Reversed history for list view (newest first)
  const reversedHist = $derived([...hist].reverse());

  function toggleView() {
    viewMode = viewMode === 'chart' ? 'list' : 'chart';
    hoveredIndex = null;
  }

  function isSameDay(a: Date, b: Date): boolean {
    return a.getFullYear() === b.getFullYear()
      && a.getMonth() === b.getMonth()
      && a.getDate() === b.getDate();
  }

  function formatHistoryTime(ts: number): string {
    const date = new Date(ts);
    const refNow = new Date(now);
    if (isSameDay(date, refNow)) {
      return new Intl.DateTimeFormat('zh-CN', {
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
        hour12: false,
      }).format(date);
    }

    if (date.getFullYear() === refNow.getFullYear()) {
      return new Intl.DateTimeFormat('zh-CN', {
        month: '2-digit',
        day: '2-digit',
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
      }).format(date);
    }

    return new Intl.DateTimeFormat('zh-CN', {
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }).format(date);
  }

  function formatHistoryTooltip(ts: number): string {
    return new Intl.DateTimeFormat('zh-CN', {
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hour12: false,
    }).format(new Date(ts));
  }

  function handleSparklineHover(event: MouseEvent) {
    if (spark.points.length === 0) return;
    const svg = event.currentTarget as SVGElement;
    const rect = svg.getBoundingClientRect();
    if (rect.width <= 0) return;
    const pointerX = ((event.clientX - rect.left) / rect.width) * spark.width;
    let nearest = 0;
    let bestDist = Infinity;
    for (let i = 0; i < spark.points.length; i++) {
      const dist = Math.abs(spark.points[i].x - pointerX);
      if (dist < bestDist) {
        bestDist = dist;
        nearest = i;
      }
    }
    hoveredIndex = nearest;
  }

  function handleSparklineLeave() {
    hoveredIndex = null;
  }

  const hoveredEntry = $derived(hoveredIndex !== null ? hist[hoveredIndex] : null);
  const hoveredPoint = $derived(hoveredIndex !== null ? spark.points[hoveredIndex] : null);
  const hoveredTarget = $derived(
    hoveredEntry?.selectedTag ? parseNodeName(hoveredEntry.selectedTag) : undefined,
  );
  const activeTarget = $derived(hoveredEntry ? hoveredTarget : latestTarget);
  const activeTargetRaw = $derived(hoveredEntry ? hoveredEntry.selectedTag : latestEntry?.selectedTag);
</script>

<div class="delay-portal-popover">
  <div class="popover-header">
    <div class="popover-title-group">
      <span class="popover-title">历史延迟</span>
      <span class="popover-count">{hist.length}</span>
    </div>
    <Button variant="ghost" size="icon-xs" onclick={toggleView} title={viewMode === 'chart' ? '切换列表' : '切换图表'}>
      {#if viewMode === 'chart'}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/>
          <line x1="3" y1="6" x2="3.01" y2="6"/><line x1="3" y1="12" x2="3.01" y2="12"/><line x1="3" y1="18" x2="3.01" y2="18"/>
        </svg>
      {:else}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <polyline points="22,12 18,12 15,21 9,3 6,12 2,12"/>
        </svg>
      {/if}
    </Button>
  </div>

  {#if viewMode === 'chart'}
    <div class="chart-well">
      <svg
        class="sparkline"
        viewBox={`0 0 ${spark.width} ${spark.height}`}
        role="img"
        aria-label="延迟历史折线图"
        onmousemove={handleSparklineHover}
        onmouseleave={handleSparklineLeave}
      >
        <defs>
          <linearGradient id={gradientId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color={delayState.bar} stop-opacity="0.24" />
            <stop offset="100%" stop-color={delayState.bar} stop-opacity="0.01" />
          </linearGradient>
        </defs>

        <!-- Subtle horizontal reference hairlines -->
        <line
          x1="6"
          y1={spark.height * 0.25}
          x2={spark.width - 6}
          y2={spark.height * 0.25}
          class="spark-grid-line"
        />
        <line
          x1="6"
          y1={spark.height * 0.6}
          x2={spark.width - 6}
          y2={spark.height * 0.6}
          class="spark-grid-line"
        />
        <line
          x1="6"
          y1={spark.baselineY}
          x2={spark.width - 6}
          y2={spark.baselineY}
          class="spark-baseline"
        />

        <!-- Soft gradient area fills under each continuous reachable segment -->
        {#each spark.segments as segment, segIndex (segIndex)}
          {#if segment.areaPath}
            <path d={segment.areaPath} fill={`url(#${gradientId})`} />
          {/if}
          {#if segment.points.length >= 2}
            <path
              d={segment.linePath}
              fill="none"
              stroke={delayState.bar}
              stroke-width="1.75"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          {/if}
        {/each}

        <!-- Hover guide line -->
        {#if hoveredPoint}
          <line
            x1={hoveredPoint.x.toFixed(1)}
            y1="4"
            x2={hoveredPoint.x.toFixed(1)}
            y2={spark.baselineY}
            class="spark-cursor-line"
          />
        {/if}

        <!-- Discrete markers: isolated single alive points, failed samples, latest & hovered points -->
        {#each spark.points as point, i (i)}
          {@const isHovered = hoveredIndex === i}
          {@const isLatest = i === spark.points.length - 1}
          {@const isIsolatedAlive = point.alive
            && !(i > 0 && spark.points[i - 1].alive)
            && !(i < spark.points.length - 1 && spark.points[i + 1].alive)}
          {#if !point.alive}
            {#if isHovered}
              <circle
                cx={point.x.toFixed(1)}
                cy={point.y.toFixed(1)}
                r="5.5"
                fill="var(--destructive)"
                opacity="0.18"
              />
            {/if}
            <circle
              cx={point.x.toFixed(1)}
              cy={point.y.toFixed(1)}
              r={isHovered ? 3 : 2.2}
              fill="var(--popover)"
              stroke="var(--destructive)"
              stroke-width="1.5"
            />
          {:else if isHovered}
            <circle
              cx={point.x.toFixed(1)}
              cy={point.y.toFixed(1)}
              r="6"
              fill={delayState.bar}
              opacity="0.2"
            />
            <circle
              cx={point.x.toFixed(1)}
              cy={point.y.toFixed(1)}
              r="3.1"
              fill="var(--popover)"
              stroke={delayState.bar}
              stroke-width="1.8"
            />
          {:else if isIsolatedAlive || isLatest}
            {#if spark.points.length === 1}
              <circle
                cx={point.x.toFixed(1)}
                cy={point.y.toFixed(1)}
                r="6"
                fill={delayState.bar}
                opacity="0.16"
              />
            {/if}
            <circle
              cx={point.x.toFixed(1)}
              cy={point.y.toFixed(1)}
              r="2.6"
              fill={delayState.bar}
              stroke="var(--popover)"
              stroke-width="1.2"
            />
          {/if}
        {/each}
      </svg>

      {#if aliveCount > 1}
        <div class="chart-scale-row">
          <span>{spark.minDelay}–{spark.maxDelay} ms</span>
          {#if failedCount > 0}
            <span class="chart-failed-badge">{failedCount} 次超时</span>
          {/if}
        </div>
      {/if}
    </div>
  {:else}
    <div class="delay-list">
      {#each reversedHist as entry, i (i)}
        <div class="delay-list-item">
          <span class="delay-list-time" title={formatHistoryTooltip(entry.at)}>{formatHistoryTime(entry.at)}</span>
          {#if entry.selectedTag}
            {@const entryTarget = parseNodeName(entry.selectedTag)}
            <span class="delay-list-target" title={entry.selectedTag}>
              {#if entryTarget.flagCode}
                <span
                  class="target-country-flag fi fi-{entryTarget.flagCode.toLowerCase()}"
                  role="img"
                  aria-label="国旗 {entryTarget.flagCode}"
                ></span>
              {:else if entryTarget.emoji}
                <span class="target-emoji">{entryTarget.emoji}</span>
              {/if}
              <span class="delay-list-target-name">{entryTarget.cleanName}</span>
            </span>
          {/if}
          <span class="delay-list-bar-wrap">
            <span
              class="delay-list-bar"
              style="width: {entry.delay > 0 ? Math.min(100, (entry.delay / spark.maxDelay) * 100) : 0}%; background: {entry.delay > 0 ? delayState.bar : 'var(--destructive)'};"
            ></span>
          </span>
          <span class="delay-list-value" style="color: {entry.delay > 0 ? delayState.color : 'var(--destructive)'};">
            {entry.delay > 0 ? entry.delay + 'ms' : '超时'}
          </span>
        </div>
      {/each}
    </div>
  {/if}

  {#if latestEntry}
    <div class="popover-stats">
      {#if hoveredEntry}
        <span class="popover-stats-summary">
          <strong class="stat-emphasis" style="color: {hoveredEntry.delay > 0 ? delayState.color : 'var(--destructive)'};">
            {hoveredEntry.delay > 0 ? `${hoveredEntry.delay}ms` : '超时'}
          </strong>
          <span class="stat-sep">·</span>
          <span>{formatHistoryTooltip(hoveredEntry.at)}</span>
        </span>
      {:else}
        <span class="popover-stats-summary">
          <span>最新</span>
          <strong class="stat-emphasis" style="color: {currentAlive === false ? 'var(--destructive)' : delayState.color};">
            {currentAlive === false ? '失败' : currentAlive && currentDelay != null ? `${currentDelay}ms` : '暂无结果'}
          </strong>
          <span class="stat-sep">·</span>
          <span>均 {averageDelayLabel}</span>
        </span>
      {/if}
      {#if activeTarget && activeTargetRaw}
        <span class="popover-stats-target" title={activeTargetRaw}>
          {#if node.actualTarget && node.actualTarget !== node.tag}
            <span class="popover-target-prefix">出口</span>
          {/if}
          {#if activeTarget.flagCode}
            <span
              class="target-country-flag popover-target-flag fi fi-{activeTarget.flagCode.toLowerCase()}"
              role="img"
              aria-label="国旗 {activeTarget.flagCode}"
            ></span>
          {:else if activeTarget.emoji}
            <span class="target-emoji">{activeTarget.emoji}</span>
          {/if}
          <span>{activeTarget.cleanName}</span>
        </span>
      {/if}
    </div>
  {/if}
  {#if currentProbeAt && !hoveredEntry}
    <span class="popover-time">测于 {lastProbeLabel}</span>
  {/if}
</div>

<style>
  .delay-portal-popover {
    width: 256px;
    max-width: calc(100vw - 16px);
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--popover, var(--dialog-bg, #fff));
    border: 1px solid var(--border);
    box-shadow: 0 12px 28px rgba(15, 23, 42, 0.14), 0 0 0 0.5px rgba(15, 23, 42, 0.04);
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  :global(.dark) .delay-portal-popover {
    box-shadow: 0 14px 32px rgba(0, 0, 0, 0.48), 0 0 0 0.5px rgba(255, 255, 255, 0.06);
  }

  .popover-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .popover-title-group {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .popover-title {
    font-size: 11px;
    font-weight: 600;
    color: var(--foreground);
    letter-spacing: 0.01em;
  }

  .popover-count {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 17px;
    height: 16px;
    padding: 0 5px;
    border-radius: 999px;
    background: var(--muted);
    color: var(--muted-foreground);
    font-family: var(--font-mono);
    font-size: 10px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .chart-well {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 6px 6px 5px;
    border-radius: 8px;
    border: 1px solid color-mix(in srgb, var(--border) 68%, transparent);
    background: color-mix(in srgb, var(--surface) 82%, var(--popover));
  }

  .sparkline {
    display: block;
    width: 100%;
    height: auto;
    overflow: visible;
    cursor: crosshair;
  }

  .spark-grid-line {
    stroke: var(--border);
    stroke-width: 0.75;
    stroke-dasharray: 2 3;
    opacity: 0.7;
  }

  .spark-baseline {
    stroke: var(--border);
    stroke-width: 0.75;
    opacity: 0.85;
  }

  .spark-cursor-line {
    stroke: var(--muted-foreground);
    stroke-width: 0.85;
    stroke-dasharray: 2 2;
    opacity: 0.55;
  }

  .chart-scale-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 0 4px;
    font-family: var(--font-mono);
    font-size: 9.5px;
    font-variant-numeric: tabular-nums;
    color: var(--muted-foreground);
  }

  .chart-failed-badge {
    color: var(--destructive);
    font-family: inherit;
    font-weight: 500;
  }

  .popover-stats-target,
  .delay-list-target {
    display: inline-flex;
    align-items: center;
  }

  .target-country-flag {
    display: inline-block;
    width: 12px;
    height: 9px;
    margin-right: 3px;
    border-radius: 1.5px;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--border) 82%, transparent);
    overflow: hidden;
    flex-shrink: 0;
  }

  .popover-target-flag {
    width: 14px;
    height: 10.5px;
    margin-right: 0;
  }

  .target-emoji {
    margin-right: 2px;
    font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  }

  .delay-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    height: 150px;
    overflow-y: auto;
    padding-right: 2px;
  }

  .delay-list-item {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 18px;
  }

  .delay-list-time {
    font-size: 9px;
    font-family: var(--font-mono);
    color: var(--muted-foreground);
    flex-shrink: 0;
    width: 78px;
    text-align: right;
  }

  .delay-list-bar-wrap {
    flex: 1;
    height: 4px;
    background: var(--muted);
    border-radius: 2px;
    overflow: hidden;
    min-width: 36px;
  }

  .delay-list-target {
    width: 68px;
    flex-shrink: 0;
    min-width: 0;
    font-size: 9px;
    font-family: var(--font-mono);
    color: var(--foreground);
  }

  .delay-list-target-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .delay-list-bar {
    height: 100%;
    border-radius: 2px;
    transition: width 0.2s ease;
  }

  .delay-list-value {
    font-size: 9px;
    font-family: var(--font-mono);
    font-weight: 600;
    flex-shrink: 0;
    width: 36px;
    text-align: right;
  }

  .popover-stats {
    display: flex;
    min-width: 0;
    flex-direction: column;
    gap: 3px;
    font-size: 10.5px;
    font-family: var(--font-mono);
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }

  .popover-stats-summary {
    display: inline-flex;
    align-items: baseline;
    gap: 4px;
    white-space: nowrap;
  }

  .stat-emphasis {
    font-weight: 700;
  }

  .stat-sep {
    opacity: 0.45;
  }

  .popover-stats-target {
    min-width: 0;
    gap: 4px;
    color: var(--foreground);
    font-family: inherit;
    font-size: 10.5px;
    line-height: 1.35;
  }

  .popover-target-prefix {
    flex-shrink: 0;
    color: var(--muted-foreground);
  }

  .popover-stats-target > span:last-child {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .popover-time {
    font-size: 10px;
    color: var(--muted-foreground);
    opacity: 0.78;
  }
</style>
