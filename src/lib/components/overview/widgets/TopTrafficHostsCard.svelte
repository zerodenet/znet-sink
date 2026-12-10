<script lang="ts">
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { formatOverviewBytes } from '$lib/services/overview-traffic';
  import { rankSessionTraffic } from '$lib/features/overview-widgets/metrics';
  import type { DigestTrafficRank } from '$lib/features/observations/overview-digest.svelte';
  import type { GuiConnectionItem } from '$lib/types/gui-api';

  let {
    connections = [],
    topHosts = null,
    topProcesses = null,
    ready,
  }: {
    connections?: readonly GuiConnectionItem[];
    topHosts?: DigestTrafficRank | null;
    topProcesses?: DigestTrafficRank | null;
    ready: boolean;
  } = $props();

  let mode = $state<'host' | 'process'>('host');
  const ranked = $derived.by(() => {
    if (!ready) return { totalBytes: 0, items: [] };
    if (mode === 'host' && topHosts) return topHosts;
    if (mode === 'process' && topProcesses) return topProcesses;
    return rankSessionTraffic(connections, mode, 5);
  });
</script>

<section class="rank-card" aria-label="流量排行">
  <header class="card-head">
    <span class="card-title">流量排行</span>
    <SegmentedControl.Root
      bind:value={() => mode, (v) => { if (v === 'host' || v === 'process') mode = v; }}
      aria-label="排行维度"
      class="rank-segment"
    >
      <SegmentedControl.Item value="host">域名</SegmentedControl.Item>
      <SegmentedControl.Item value="process">进程</SegmentedControl.Item>
    </SegmentedControl.Root>
  </header>

  {#if !ready}
    <div class="card-empty">内核未就绪</div>
  {:else if ranked.items.length === 0}
    <div class="card-empty">当前会话尚无带流量计数的连接样本</div>
  {:else}
    <ul class="rank-list">
      {#each ranked.items as item (item.label)}
        <li>
          <div class="rank-row-head">
            <span class="rank-label" title={item.label}>{item.label}</span>
            <span class="rank-bytes">{formatOverviewBytes(item.bytes)}</span>
            <span class="rank-pct">{item.percent.toFixed(1)}%</span>
          </div>
          <div class="rank-track" aria-hidden="true">
            <div class="rank-fill" style={`width:${Math.max(3, Math.min(100, item.percent))}%;`}></div>
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  <footer class="card-caption">基于当前会话已观测连接样本（非全局历史累计）</footer>
</section>

<style>
  .rank-card {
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
  :global(.rank-segment) {
    transform: scale(0.9);
    transform-origin: right center;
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
  .rank-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 7px;
    flex: 1;
  }
  .rank-row-head {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .rank-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--foreground);
  }
  .rank-bytes {
    font-weight: 500;
    color: var(--foreground);
  }
  .rank-pct {
    color: var(--muted-foreground);
    min-width: 36px;
    text-align: right;
  }
  .rank-track {
    margin-top: 3px;
    height: 4px;
    border-radius: 999px;
    background: var(--muted);
    overflow: hidden;
  }
  .rank-fill {
    height: 100%;
    border-radius: 999px;
    background: var(--traffic-down, #087E8B);
  }
  .card-caption {
    font-size: 10.5px;
    color: var(--muted-foreground);
    border-top: 1px solid var(--border);
    padding-top: 6px;
  }
</style>
