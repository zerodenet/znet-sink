<script lang="ts">
  import { onMount } from 'svelte';
  import { ChevronRight, Puzzle, RefreshCw } from '@lucide/svelte';
  import {
    pluginApi,
    type PluginWidgetAction,
    type PluginWidgetData,
    type PluginWidgetTone,
    type PluginWidgetView,
  } from '$lib/services/plugins';
  import { getAppErrorMessage } from '$lib/services/core';

  let {
    widget,
    onOpenAction,
  }: {
    widget: PluginWidgetView;
    onOpenAction?: (pluginId: string, action: PluginWidgetAction) => void;
  } = $props();

  let data = $state<PluginWidgetData | null>(null);
  let loading = $state(true);
  let refreshing = $state(false);
  let error = $state<string | null>(null);
  let requestSeq = 0;
  let disposed = false;

  async function refresh(manual = false) {
    const seq = ++requestSeq;
    if (manual) refreshing = true;
    else if (!data) loading = true;
    try {
      const next = await pluginApi.renderWidget(widget.plugin_id, widget.id);
      if (disposed || seq !== requestSeq) return;
      data = next;
      error = null;
    } catch (reason) {
      if (disposed || seq !== requestSeq) return;
      error = getAppErrorMessage(reason, '插件小组件加载失败');
    } finally {
      if (!disposed && seq === requestSeq) {
        loading = false;
        refreshing = false;
      }
    }
  }

  onMount(() => {
    void refresh(false);
    const intervalSecs = widget.refresh_interval_seconds;
    const timer =
      typeof intervalSecs === 'number' && intervalSecs >= 10
        ? window.setInterval(() => {
            if (document.visibilityState !== 'hidden') {
              void refresh(false);
            }
          }, Math.min(intervalSecs, 3600) * 1000)
        : null;
    return () => {
      disposed = true;
      requestSeq++;
      if (timer !== null) window.clearInterval(timer);
    };
  });

  function toneClass(tone?: PluginWidgetTone): string {
    switch (tone) {
      case 'success':
        return 'tone-success';
      case 'warning':
        return 'tone-warning';
      case 'danger':
        return 'tone-danger';
      default:
        return '';
    }
  }

  function clampedPercent(value: number): number {
    if (!Number.isFinite(value)) return 0;
    return Math.max(0, Math.min(100, value));
  }

  function formatUpdatedTime(unixMs?: number): string | null {
    if (typeof unixMs !== 'number' || !Number.isFinite(unixMs) || unixMs <= 0) return null;
    try {
      return new Date(unixMs).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    } catch {
      return null;
    }
  }

  const updatedLabel = $derived(formatUpdatedTime(data?.updatedAtUnixMs));
</script>

<section
  class="plugin-widget-card"
  aria-label={data?.title ?? widget.title}
  data-plugin-widget={`${widget.plugin_id}:${widget.id}`}
>
  <header class="card-head">
    <div class="title-group">
      <span class="card-title" title={data?.title ?? widget.title}>{data?.title ?? widget.title}</span>
      {#if data?.statusLabel}
        <span class={`status-pill ${toneClass(data.statusTone)}`}>{data.statusLabel}</span>
      {/if}
    </div>
    <div class="head-actions">
      <button
        data-slot="surface-button"
        type="button"
        class="icon-action"
        disabled={refreshing}
        onclick={() => void refresh(true)}
        aria-label={`刷新 ${data?.title ?? widget.title}`}
        title="刷新"
      >
        <RefreshCw size={12} class={refreshing ? 'spin' : ''} />
      </button>
      {#if data?.action && onOpenAction}
        <button
          data-slot="surface-button"
          type="button"
          class="card-action"
          onclick={() => data?.action && onOpenAction?.(widget.plugin_id, data.action)}
        >
          {data.action.label}<ChevronRight size={12} />
        </button>
      {/if}
    </div>
  </header>

  {#if data?.subtitle}
    <p class="card-subtitle">{data.subtitle}</p>
  {/if}

  {#if loading && !data}
    <div class="card-empty">正在读取插件数据…</div>
  {:else if error && !data}
    <div class="card-error" role="alert">
      <span>{error}</span>
      <button data-slot="surface-button" type="button" class="retry-btn" onclick={() => void refresh(true)}>
        重试
      </button>
    </div>
  {:else if data}
    {#if data.metrics && data.metrics.length > 0}
      <div class="metric-grid">
        {#each data.metrics as metric (metric.label)}
          <div class="metric-box">
            <span class="metric-label">{metric.label}</span>
            <strong class={`metric-value ${toneClass(metric.tone)}`}>{metric.value}</strong>
          </div>
        {/each}
      </div>
    {/if}

    {#if data.progress}
      <div class="progress-block">
        {#if data.progress.label || data.progress.detail}
          <div class="progress-head">
            <span>{data.progress.label ?? ''}</span>
            <span class="progress-detail">{data.progress.detail ?? `${Math.round(clampedPercent(data.progress.percent))}%`}</span>
          </div>
        {/if}
        <div class="progress-track" role="progressbar" aria-valuenow={Math.round(clampedPercent(data.progress.percent))} aria-valuemin={0} aria-valuemax={100}>
          <div
            class={`progress-fill ${toneClass(data.progress.tone)}`}
            style={`width: ${clampedPercent(data.progress.percent)}%`}
          ></div>
        </div>
      </div>
    {/if}

    {#if data.rows && data.rows.length > 0}
      <ul class="kv-rows">
        {#each data.rows as row (row.label)}
          <li>
            <span class="kv-label" title={row.label}>{row.label}</span>
            <span class={`kv-value ${toneClass(row.tone)}`} title={row.value}>{row.value}</span>
          </li>
        {/each}
      </ul>
    {/if}

    {#if error}
      <p class="inline-error" role="alert">{error}</p>
    {/if}
  {/if}

  <footer class="card-caption">
    <span class="plugin-source"><Puzzle size={11} />{widget.plugin_name}</span>
    {#if updatedLabel}
      <span>更新于 {updatedLabel}</span>
    {/if}
  </footer>
</section>

<style>
  .plugin-widget-card {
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
    min-width: 0;
  }
  .title-group {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .card-title {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .status-pill {
    font-size: 10px;
    font-weight: 500;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--muted);
    color: var(--muted-foreground);
    white-space: nowrap;
    flex-shrink: 0;
  }
  .status-pill.tone-success {
    background: color-mix(in srgb, var(--success) 15%, transparent);
    color: var(--success);
  }
  .status-pill.tone-warning {
    background: color-mix(in srgb, var(--warning) 16%, transparent);
    color: var(--warning);
  }
  .status-pill.tone-danger {
    background: color-mix(in srgb, var(--destructive) 15%, transparent);
    color: var(--destructive);
  }
  .head-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }
  .icon-action,
  .card-action,
  .retry-btn {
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
  .icon-action {
    padding: 4px;
  }
  .icon-action:hover:not(:disabled),
  .card-action:hover,
  .retry-btn:hover {
    background: var(--muted);
    color: var(--foreground);
  }
  .icon-action:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .card-subtitle {
    margin: -4px 0 0;
    font-size: 11px;
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .card-empty,
  .card-error {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 82px;
    font-size: 11.5px;
    color: var(--muted-foreground);
    text-align: center;
  }
  .card-error {
    color: var(--destructive);
  }
  .metric-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(84px, 1fr));
    gap: 8px;
  }
  .metric-box {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 7px 9px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--muted) 55%, transparent);
    min-width: 0;
  }
  .metric-label {
    font-size: 10.5px;
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .metric-value {
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
    font-variant-numeric: tabular-nums;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .progress-block {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .progress-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 11px;
    color: var(--muted-foreground);
  }
  .progress-detail {
    font-variant-numeric: tabular-nums;
    color: var(--foreground);
    font-weight: 500;
  }
  .progress-track {
    height: 6px;
    width: 100%;
    border-radius: 999px;
    background: var(--muted);
    overflow: hidden;
  }
  .progress-fill {
    height: 100%;
    border-radius: 999px;
    background: var(--primary);
    transition: width 0.25s ease;
  }
  .progress-fill.tone-success { background: var(--success); }
  .progress-fill.tone-warning { background: var(--warning); }
  .progress-fill.tone-danger { background: var(--destructive); }
  .kv-rows {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex: 1;
  }
  .kv-rows li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    font-size: 11.5px;
  }
  .kv-label {
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .kv-value {
    color: var(--foreground);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tone-success { color: var(--success); }
  .tone-warning { color: var(--warning); }
  .tone-danger { color: var(--destructive); }
  .inline-error {
    margin: 0;
    font-size: 10.5px;
    color: var(--destructive);
  }
  .card-caption {
    margin-top: auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 10.5px;
    color: var(--muted-foreground);
    border-top: 1px solid var(--border);
    padding-top: 8px;
  }
  .plugin-source {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.spin) {
    animation: znet-widget-spin 0.9s linear infinite;
  }
  @keyframes znet-widget-spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }
</style>
