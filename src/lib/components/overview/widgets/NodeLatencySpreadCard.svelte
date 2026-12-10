<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
  import FlaggedText from '$lib/components/FlaggedText.svelte';
  import { buildNodeLatencySpread } from '$lib/features/overview-widgets/metrics';
  import type { PolicyGroup } from '$lib/types/gui-api';

  let {
    groups,
    now,
    ready,
    onOpenNodes,
  }: {
    groups: readonly PolicyGroup[];
    now: number;
    ready: boolean;
    onOpenNodes?: () => void;
  } = $props();

  const spread = $derived(buildNodeLatencySpread(groups, now, ready, 8));
  const ticks = $derived([0, 0.25, 0.5, 0.75, 1].map((ratio) => Math.round(spread.scaleMaxMs * ratio)));
</script>

<section class="spread-card" aria-label="节点延迟分布">
  <header class="card-head">
    <div class="head-left">
      <span class="card-title">节点延迟分布</span>
      {#if spread.fastestMs != null && spread.slowestMs != null}
        <span class="summary-meta">
          最快 <strong>{spread.fastestMs} ms</strong> · 最慢 <strong>{spread.slowestMs} ms</strong>
        </span>
      {/if}
    </div>
    {#if onOpenNodes}
      <button data-slot="surface-button" type="button" class="card-action" onclick={onOpenNodes}>
        节点与测速<ChevronRight size={12} />
      </button>
    {/if}
  </header>

  {#if !ready}
    <div class="card-empty">内核未就绪</div>
  {:else if spread.items.length === 0}
    <div class="card-empty">最近 5 分钟内尚无节点测速样本，可在节点页手动测速或等待自动观测</div>
  {:else}
    <div class="scale-header" aria-hidden="true">
      <span></span>
      <div class="scale-ticks">
        {#each ticks as tick}
          <span>{tick} ms</span>
        {/each}
      </div>
      <span></span>
    </div>
    <ul class="spread-list">
      {#each spread.items as item (item.tag)}
        {@const pct = Math.max(2, Math.min(98, (item.delayMs / spread.scaleMaxMs) * 100))}
        <li>
          <span class="node-tag" title={item.tag}><FlaggedText text={item.tag} /></span>
          <div class="track" aria-hidden="true">
            <div class="track-line" style={`width:${pct}%;`}></div>
            <span class="track-dot" style={`left:${pct}%;`}></span>
          </div>
          <span class="node-ms">{item.delayMs} ms</span>
        </li>
      {/each}
    </ul>
  {/if}

  {#if spread.unreachableCount > 0}
    <footer class="card-caption">最近探测不可达或超时：{spread.unreachableCount} 个节点</footer>
  {/if}
</section>

<style>
  .spread-card {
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
    flex-wrap: wrap;
  }
  .head-left {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  .card-title {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
  }
  .summary-meta {
    font-size: 11px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }
  .summary-meta strong {
    color: var(--foreground);
    font-weight: 600;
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
    min-height: 72px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 11.5px;
    color: var(--muted-foreground);
    text-align: center;
  }
  .scale-header,
  .spread-list li {
    display: grid;
    grid-template-columns: minmax(90px, 160px) minmax(0, 1fr) 54px;
    align-items: center;
    gap: 10px;
  }
  .scale-ticks {
    display: flex;
    justify-content: space-between;
    font-size: 10px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }
  .spread-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .node-tag {
    font-size: 11.5px;
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .track {
    position: relative;
    height: 12px;
    display: flex;
    align-items: center;
    background: linear-gradient(
      to right,
      var(--border) 1px,
      transparent 1px
    );
    background-size: 25% 100%;
  }
  .track-line {
    height: 2px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--traffic-down, #087E8B) 45%, transparent);
  }
  .track-dot {
    position: absolute;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--traffic-down, #087E8B);
    transform: translateX(-50%);
  }
  .node-ms {
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
    text-align: right;
    color: var(--foreground);
  }
  .card-caption {
    font-size: 10.5px;
    color: var(--muted-foreground);
    border-top: 1px solid var(--border);
    padding-top: 6px;
  }
  @media (max-width: 560px) {
    .scale-header,
    .spread-list li {
      grid-template-columns: minmax(72px, 110px) minmax(0, 1fr) 46px;
    }
  }
</style>
