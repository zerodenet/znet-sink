<script lang="ts">
  import { Activity, Check, ChevronRight, CircleCheck, Copy, Globe, RefreshCw, TriangleAlert } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import type { OverviewModel } from '../model';
  import type { OverviewNetwork } from '../types';

  let {
    model,
    network,
    attentionCount,
    showHostLoad = false,
    refreshing = false,
    busy = false,
    onOpenDns,
    onOpenChecks,
    onOpenHost,
    onRefresh,
  }: {
    model: OverviewModel;
    network: OverviewNetwork;
    attentionCount: number;
    showHostLoad?: boolean;
    refreshing?: boolean;
    busy?: boolean;
    onOpenDns: () => void;
    onOpenChecks: () => void;
    onOpenHost: () => void;
    onRefresh: () => void;
  } = $props();

  let copied = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  const hasLiveIp = $derived(Boolean(network.ip && !network.error && !network.loading));

  const dnsLabel = $derived(
    !model.tunConfirmed
      ? 'DNS 待确认'
      : !model.tunSnapshot?.enabled
        ? 'TUN DNS 未接管'
        : model.tunSnapshot.dnsHijack
          ? model.tunSnapshot.fakeIpEnabled
            ? 'Fake-IP'
            : 'Real DNS'
          : '系统 DNS',
  );

  const dnsTone = $derived<'fakeip' | 'realdns' | 'muted'>(
    !model.tunConfirmed || !model.tunSnapshot?.enabled || !model.tunSnapshot.dnsHijack
      ? 'muted'
      : model.tunSnapshot.fakeIpEnabled
        ? 'fakeip'
        : 'realdns',
  );

  async function copyIp() {
    if (!hasLiveIp || !network.ip) return;
    try {
      await navigator.clipboard?.writeText(network.ip);
      copied = true;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copied = false;
        copyTimer = null;
      }, 1800);
    } catch {
      // Clipboard may be unavailable in restricted contexts.
    }
  }
</script>

<section
  class="network-summary-card"
  class:with-host={showHostLoad && !!model.hostLoad}
  aria-label="网络检查摘要"
>
  <div class="summary-cell ip-cell" title={network.error ?? network.description}>
    <div class="cell-head">
      <span>出口网络</span>
      {#if copied}
        <span class="copied-hint"><Check size={10} />已复制</span>
      {:else if network.loading}
        <span class="cell-meta">检测中</span>
      {:else if network.error}
        <span class="cell-meta error">检测失败</span>
      {/if}
    </div>
    <div class="cell-body ip-body">
      {#if hasLiveIp}
        {#if network.countryCode}
          <span
            class="network-flag fi fi-{network.countryCode}"
            role="img"
            aria-label={`国旗 ${network.countryCode.toUpperCase()}`}
          ></span>
        {:else}
          <span class="flag-fallback" aria-label="地区未知"><Globe size={13} /></span>
        {/if}
        <button
          data-slot="surface-button"
          type="button"
          class="ip-copy-btn"
          onclick={copyIp}
          title={`点击复制 ${network.ip}`}
          aria-label={`复制出口 IP ${network.ip}`}
        >
          <strong class="mono ip-value">{network.ip}</strong>
          <span class="copy-icon" aria-hidden="true">
            {#if copied}<Check size={11} />{:else}<Copy size={11} />{/if}
          </span>
        </button>
        <span class="location-sep" aria-hidden="true">·</span>
        <span class="network-location" title={network.location || '地区未知'}>
          {network.location || '地区未知'}
        </span>
      {:else}
        <span class="flag-fallback" aria-hidden="true"><Globe size={13} /></span>
        <strong class="mono ip-value" class:error={!!network.error}>
          {network.loading ? '检测中…' : network.error ? '检测失败' : '待检测'}
        </strong>
      {/if}
    </div>
  </div>

  <div class="summary-cell dns-cell">
    <div class="cell-head">
      <span>DNS 接管</span>
    </div>
    <div class="cell-body">
      <button
        data-slot="surface-button"
        type="button"
        class="cell-trigger"
        onclick={onOpenDns}
      >
        <span class="dns-value">
          <span class="mode-dot {dnsTone}" aria-hidden="true"></span>
          <span>{dnsLabel}</span>
        </span>
        <ChevronRight size={12} class="chevron" />
      </button>
    </div>
  </div>

  <div class="summary-cell check-cell">
    <div class="cell-head">
      <span>运行自测</span>
      {#if model.selfTestAge && model.selfTestAge !== '尚未取得'}
        <span class="cell-meta">{model.selfTestAge}</span>
      {/if}
    </div>
    <div class="cell-body">
      <button
        data-slot="surface-button"
        type="button"
        class="checks-pill"
        class:warning={model.findings.length > 0}
        class:passed={model.selfTestPassed}
        onclick={onOpenChecks}
      >
        <span class="checks-pill-main">
          {#if model.findings.length}
            <TriangleAlert size={12} />{attentionCount} 项需关注
          {:else if model.selfTestPassed}
            <CircleCheck size={12} />自测通过
          {:else}
            <RefreshCw size={12} />自测待确认
          {/if}
        </span>
        <ChevronRight size={11} class="chevron" />
      </button>
    </div>
  </div>

  {#if showHostLoad && model.hostLoad}
    <div class="summary-cell host-cell">
      <div class="cell-head">
        <span>宿主机负载</span>
      </div>
      <div class="cell-body">
        <button
          data-slot="surface-button"
          type="button"
          class="cell-trigger"
          onclick={onOpenHost}
          title={`宿主机负载 · CPU ${model.hostLoad.cpuLabel} · 内存 ${model.hostLoad.memoryLabel} · 内核 ${model.hostLoad.processRssLabel}`}
        >
          <span class="dns-value">
            <Activity size={12} class="host-icon" />
            <span class="truncate">{model.hostLoad.summary}</span>
          </span>
          <ChevronRight size={12} class="chevron" />
        </button>
      </div>
    </div>
  {/if}

  <div class="action-cell">
    <Button
      variant="outline"
      size="sm"
      onclick={onRefresh}
      disabled={refreshing || busy || network.loading}
    >
      <RefreshCw size={12} class={refreshing ? 'animate-spin' : ''} />
      {refreshing ? '检测中' : '检查网络'}
    </Button>
  </div>
</section>

<style>
  .network-summary-card {
    display: grid;
    grid-template-columns: minmax(220px, 1.55fr) minmax(136px, 0.9fr) minmax(170px, 1.05fr) auto;
    align-items: stretch;
    width: 100%;
    min-width: 0;
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
  }

  .network-summary-card.with-host {
    grid-template-columns: minmax(200px, 1.4fr) minmax(124px, 0.85fr) minmax(160px, 1fr) minmax(144px, 0.95fr) auto;
  }

  .summary-cell {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 5px;
    min-width: 0;
    padding: 10px 14px;
  }

  .summary-cell + .summary-cell,
  .action-cell {
    border-left: 1px solid var(--border);
  }

  .cell-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 11px;
    font-weight: 500;
    line-height: 1.2;
    color: var(--muted-foreground);
  }

  .cell-meta {
    font-size: 10.5px;
    font-weight: 400;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .cell-meta.error {
    color: var(--destructive);
  }

  .copied-hint {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: 10.5px;
    font-weight: 500;
    color: var(--success);
  }

  .cell-body {
    display: flex;
    align-items: center;
    min-width: 0;
    min-height: 24px;
  }

  .ip-body {
    gap: 7px;
  }

  .network-flag {
    width: 20px;
    height: 15px;
    border-radius: 3px;
    box-shadow: 0 0 0 1px var(--border);
    flex-shrink: 0;
  }

  .flag-fallback {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 15px;
    border-radius: 3px;
    background: var(--muted);
    color: var(--muted-foreground);
    flex-shrink: 0;
  }

  .ip-copy-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    padding: 2px 5px;
    margin: -2px -5px;
    border-radius: 5px;
    cursor: pointer;
    transition: background 0.12s ease;
  }

  .ip-copy-btn:hover {
    background: var(--muted);
  }

  .ip-copy-btn .copy-icon {
    display: inline-flex;
    color: var(--muted-foreground);
    opacity: 0.42;
    transition: opacity 0.12s ease, color 0.12s ease;
  }

  .ip-copy-btn:hover .copy-icon,
  .ip-copy-btn:focus-visible .copy-icon {
    opacity: 1;
    color: var(--foreground);
  }

  .mono {
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
  }

  .ip-value {
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
    white-space: nowrap;
  }

  .ip-value.error {
    color: var(--destructive);
    font-family: inherit;
    font-size: 12.5px;
  }

  .location-sep {
    color: var(--muted-foreground);
    opacity: 0.55;
    flex-shrink: 0;
  }

  .network-location {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11.5px;
    color: var(--muted-foreground);
  }

  .cell-trigger {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    width: 100%;
    min-width: 0;
    padding: 3px 6px;
    margin: -3px -6px;
    border-radius: 6px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
    cursor: pointer;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .cell-trigger:hover {
    background: var(--muted);
  }

  .dns-value {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }

  .truncate {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .host-icon {
    color: var(--muted-foreground);
    flex-shrink: 0;
  }

  .mode-dot {
    width: 6px;
    height: 6px;
    border-radius: 999px;
    flex-shrink: 0;
  }

  .mode-dot.fakeip {
    background: var(--ring);
  }

  .mode-dot.realdns {
    background: var(--success);
  }

  .mode-dot.muted {
    background: var(--muted-foreground);
    opacity: 0.6;
  }

  .checks-pill {
    display: inline-flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    max-width: 100%;
    padding: 3px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--muted);
    color: var(--muted-foreground);
    font-size: 11.5px;
    font-weight: 600;
    line-height: 1.25;
    cursor: pointer;
    transition: background 0.12s ease, border-color 0.12s ease, color 0.12s ease;
  }

  .checks-pill:hover {
    border-color: color-mix(in srgb, var(--foreground) 18%, var(--border));
    color: var(--foreground);
  }

  .checks-pill.passed {
    background: color-mix(in srgb, var(--success) 12%, transparent);
    border-color: color-mix(in srgb, var(--success) 26%, transparent);
    color: var(--success);
  }

  .checks-pill.passed:hover {
    background: color-mix(in srgb, var(--success) 18%, transparent);
    color: var(--success);
  }

  .checks-pill.warning {
    background: color-mix(in srgb, var(--warning) 12%, transparent);
    border-color: color-mix(in srgb, var(--warning) 30%, transparent);
    color: var(--warning);
  }

  .checks-pill.warning:hover {
    background: color-mix(in srgb, var(--warning) 18%, transparent);
    color: var(--warning);
  }

  .checks-pill-main {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    white-space: nowrap;
  }

  .cell-trigger :global(.chevron),
  .checks-pill :global(.chevron) {
    color: currentColor;
    opacity: 0.6;
    flex-shrink: 0;
  }

  .action-cell {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 10px 14px;
    flex-shrink: 0;
  }

  @media (max-width: 860px) {
    .network-summary-card,
    .network-summary-card.with-host {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    }

    .ip-cell {
      grid-column: 1 / -1;
    }

    .summary-cell + .summary-cell {
      border-left: 0;
      border-top: 1px solid var(--border);
    }

    .check-cell {
      border-left: 1px solid var(--border) !important;
    }

    .action-cell {
      grid-column: 1 / -1;
      justify-content: flex-end;
      border-left: 0;
      border-top: 1px solid var(--border);
      padding: 8px 14px;
    }
  }

  @media (max-width: 520px) {
    .network-summary-card,
    .network-summary-card.with-host {
      grid-template-columns: minmax(0, 1fr);
    }

    .check-cell {
      border-left: 0 !important;
    }
  }
</style>
