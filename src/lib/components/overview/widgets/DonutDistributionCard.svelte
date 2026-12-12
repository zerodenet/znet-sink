<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
  import FlaggedText from '$lib/components/FlaggedText.svelte';
  import { buildDonutArcs, type DistributionSlice } from '$lib/features/overview-widgets/metrics';

  let {
    title,
    total,
    slices,
    caption,
    emptyText = '暂无样本数据',
    unsupportedText = null,
    actionLabel,
    onAction,
  }: {
    title: string;
    total: number;
    slices: readonly DistributionSlice[];
    caption?: string;
    emptyText?: string;
    unsupportedText?: string | null;
    actionLabel?: string;
    onAction?: () => void;
  } = $props();

  const RADIUS = 32;
  const arcs = $derived(buildDonutArcs(slices, total, RADIUS));
</script>

<section class="donut-card" aria-label={title}>
  <header class="card-head">
    <span class="card-title">{title}</span>
    {#if onAction && actionLabel}
      <button data-slot="surface-button" type="button" class="card-action" onclick={onAction}>
        {actionLabel}<ChevronRight size={12} />
      </button>
    {/if}
  </header>

  {#if unsupportedText}
    <div class="card-empty">{unsupportedText}</div>
  {:else if total <= 0 || arcs.length === 0}
    <div class="card-empty">{emptyText}</div>
  {:else}
    <div class="donut-content">
      <div class="donut-visual">
        <svg viewBox="0 0 84 84" class="donut-svg" aria-hidden="true">
          <circle cx="42" cy="42" r={RADIUS} class="donut-track" />
          {#each arcs as arc (arc.key)}
            <circle
              cx="42"
              cy="42"
              r={RADIUS}
              class="donut-arc"
              stroke={arc.color}
              stroke-dasharray={arc.dashArray}
              stroke-dashoffset={arc.dashOffset}
            />
          {/each}
        </svg>
        <div class="donut-center">
          <strong>{total}</strong>
        </div>
      </div>
      <ul class="donut-legend">
        {#each slices as slice (slice.key)}
          <li>
            <span class="legend-dot" style={`background:${slice.color};`}></span>
            <span class="legend-label" title={slice.label}><FlaggedText text={slice.label} /></span>
            <span class="legend-count">{slice.count}</span>
            <span class="legend-pct">{slice.percent}%</span>
          </li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if caption}
    <footer class="card-caption">{caption}</footer>
  {/if}
</section>

<style>
  .donut-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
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
  .card-action:focus-visible {
    outline: 2px solid var(--ring);
    outline-offset: 2px;
  }
  .card-empty {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 92px;
    text-align: center;
    font-size: 11.5px;
    color: var(--muted-foreground);
    padding: 8px 4px;
  }
  .donut-content {
    display: flex;
    align-items: center;
    gap: 14px;
    min-width: 0;
    flex: 1;
  }
  .donut-visual {
    position: relative;
    width: 82px;
    height: 82px;
    flex-shrink: 0;
  }
  .donut-svg {
    width: 100%;
    height: 100%;
    transform: rotate(-90deg);
  }
  .donut-track {
    fill: none;
    stroke: var(--muted);
    stroke-width: 9;
  }
  .donut-arc {
    fill: none;
    stroke-width: 9;
    stroke-linecap: butt;
  }
  .donut-center {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .donut-center strong {
    font-size: 16px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--foreground);
  }
  .donut-legend {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
    flex: 1;
    min-width: 0;
  }
  .donut-legend li {
    display: grid;
    grid-template-columns: 8px minmax(0, 1fr) auto auto;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .legend-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }
  .legend-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--foreground);
  }
  .legend-count {
    font-weight: 500;
    color: var(--foreground);
  }
  .legend-pct {
    color: var(--muted-foreground);
    min-width: 28px;
    text-align: right;
  }
  .card-caption {
    font-size: 10.5px;
    color: var(--muted-foreground);
    border-top: 1px solid var(--border);
    padding-top: 6px;
  }
</style>
