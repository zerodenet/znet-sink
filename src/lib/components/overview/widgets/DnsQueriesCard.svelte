<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
  import { summarizeDnsOutcomes } from '$lib/features/overview-widgets/metrics';
  import {
    digestDnsToSlices,
    type DigestDnsSummary,
  } from '$lib/features/observations/overview-digest.svelte';
  import type { GuiDnsQueryRecord } from '$lib/types/gui-api';

  let {
    records = [],
    digestSummary = null,
    ready,
    supported,
    maxVisible = 6,
    onOpenDetails,
  }: {
    records?: readonly GuiDnsQueryRecord[];
    digestSummary?: DigestDnsSummary | null;
    ready: boolean;
    supported: boolean;
    maxVisible?: number;
    onOpenDetails?: () => void;
  } = $props();

  const summary = $derived.by(() => {
    if (!ready || !supported) return { total: 0, slices: [] };
    if (digestSummary) return digestDnsToSlices(digestSummary);
    return summarizeDnsOutcomes(records);
  });
  const visibleRecords = $derived.by(() => {
    if (!ready || !supported) return [];
    const source = digestSummary ? digestSummary.recent : records;
    return source.slice(0, maxVisible);
  });

  function outcomeLabel(rec: GuiDnsQueryRecord): string {
    if (rec.serverTag === 'hosts') return 'Hosts';
    if (rec.outcome === 'cache_hit') return '缓存';
    if (rec.outcome === 'fake_ip') return 'Fake-IP';
    if (rec.outcome === 'nx_domain') return 'NXDOMAIN';
    if (rec.outcome === 'error') return '失败';
    return rec.serverTag?.trim() || '上游';
  }

  function outcomeTone(rec: GuiDnsQueryRecord): 'hosts' | 'cache' | 'fakeip' | 'warn' | 'err' | 'upstream' {
    if (rec.serverTag === 'hosts') return 'hosts';
    if (rec.outcome === 'cache_hit') return 'cache';
    if (rec.outcome === 'fake_ip') return 'fakeip';
    if (rec.outcome === 'nx_domain') return 'warn';
    if (rec.outcome === 'error') return 'err';
    return 'upstream';
  }
</script>

<section class="dns-card" aria-label="DNS 查询结果">
  <header class="card-head">
    <div class="head-left">
      <span class="card-title">DNS 查询结果</span>
      {#if summary.total > 0}
        <span class="total-badge">{summary.total}</span>
      {/if}
    </div>
    {#if onOpenDetails}
      <button data-slot="surface-button" type="button" class="card-action" onclick={onOpenDetails}>
        全部明细<ChevronRight size={12} />
      </button>
    {/if}
  </header>

  {#if ready && !supported}
    <div class="card-empty">当前内核未启用近期 DNS 观测（dns_query_events_v1）</div>
  {:else if !ready}
    <div class="card-empty">内核未就绪</div>
  {:else if summary.total === 0}
    <div class="card-empty">暂无近期 DNS 解析记录</div>
  {:else}
    <!-- Compact outcome breakdown bar + inline legend -->
    <div class="summary-strip">
      <div class="ratio-bar" aria-hidden="true">
        {#each summary.slices as slice (slice.key)}
          <span
            class="ratio-seg"
            style={`width:${Math.max(3, slice.percent)}%;background:${slice.color};`}
            title={`${slice.label} ${slice.count} (${slice.percent}%)`}
          ></span>
        {/each}
      </div>
      <div class="summary-pills">
        {#each summary.slices as slice (slice.key)}
          <span class="summary-pill">
            <span class="dot" style={`background:${slice.color};`}></span>
            <span>{slice.label}</span>
            <strong class="mono">{slice.count}</strong>
          </span>
        {/each}
      </div>
    </div>

    <!-- Live recent queries list -->
    <ul class="query-list">
      {#each visibleRecords as rec, idx (`${rec.queryId}-${rec.occurredAtUnixMs}-${rec.qname}-${idx}`)}
        {@const tone = outcomeTone(rec)}
        <li class="query-row" title={rec.error ? `${rec.qname}: ${rec.error}` : rec.answers.length ? `${rec.qname} → ${rec.answers.join(', ')}` : rec.qname}>
          <span class="qname mono">{rec.qname}</span>
          <span class="qtype mono">{rec.qtype}</span>
          <span class="qbadge tone-{tone}">{outcomeLabel(rec)}</span>
          <span class="qlatency mono">{rec.latencyMs}ms</span>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .dns-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
    overflow: hidden;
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
  .head-left {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .card-title {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
    white-space: nowrap;
  }
  .total-badge {
    font-size: 10.5px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--muted-foreground);
    background: var(--muted);
    padding: 1px 6px;
    border-radius: 999px;
  }
  .card-action {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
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
    min-height: 96px;
    text-align: center;
    font-size: 11.5px;
    color: var(--muted-foreground);
    padding: 8px 4px;
  }
  .summary-strip {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .ratio-bar {
    display: flex;
    height: 5px;
    border-radius: 999px;
    overflow: hidden;
    background: var(--muted);
    gap: 1px;
  }
  .ratio-seg {
    height: 100%;
    min-width: 2px;
  }
  .summary-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
    font-size: 10.5px;
    color: var(--muted-foreground);
  }
  .summary-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .summary-pill strong {
    font-weight: 600;
    color: var(--foreground);
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    flex-shrink: 0;
  }
  .query-list {
    list-style: none;
    margin: 0;
    padding: 6px 0 0;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .query-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto auto;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    line-height: 1.4;
    padding: 2px 0;
    min-width: 0;
  }
  .qname {
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .qtype {
    font-size: 10px;
    color: var(--muted-foreground);
    white-space: nowrap;
  }
  .qbadge {
    font-size: 10px;
    padding: 0 5px;
    border-radius: 4px;
    max-width: 78px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    background: var(--muted);
    color: var(--muted-foreground);
  }
  .qbadge.tone-hosts {
    background: color-mix(in srgb, var(--primary) 14%, transparent);
    color: var(--primary);
  }
  .qbadge.tone-cache {
    background: color-mix(in srgb, var(--traffic-down, #087E8B) 14%, transparent);
    color: var(--traffic-down, #087E8B);
  }
  .qbadge.tone-fakeip {
    background: color-mix(in srgb, #4F65E5 14%, transparent);
    color: #4F65E5;
  }
  .qbadge.tone-warn {
    background: color-mix(in srgb, var(--warning, #8A5300) 16%, transparent);
    color: var(--warning, #8A5300);
  }
  .qbadge.tone-err {
    background: color-mix(in srgb, var(--destructive, #B4233B) 14%, transparent);
    color: var(--destructive, #B4233B);
  }
  .qlatency {
    font-size: 10.5px;
    color: var(--muted-foreground);
    min-width: 34px;
    text-align: right;
    white-space: nowrap;
  }
  .mono {
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
  }
</style>
