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
      <span class="sr-only">出口网络</span>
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
      <span>DNS</span>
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
      variant="ghost"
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
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 24px;
    min-width: 0;
    padding: 12px 16px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--card);
  }
  .summary-cell, .cell-body, .cell-head, .dns-value, .checks-pill-main {
    display: flex;
    align-items: center;
    min-width: 0;
    gap: 8px;
  }
  .ip-cell { flex: 1 1 260px; }
  .ip-body { flex-wrap: wrap; gap: 6px 8px; }
  .cell-head { color: var(--muted-foreground); font-size: 12px; }
  .check-cell > .cell-head > span:first-child { display: none; }
  .ip-cell > .cell-head:not(:has(.copied-hint, .cell-meta)) { display: none; }
  .check-cell > .cell-head { order: 2; }
  .cell-meta { font-size: 12px; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .copied-hint { display: inline-flex; gap: 4px; align-items: center; color: var(--success); font-size: 12px; }
  .network-flag, .flag-fallback { width: 20px; height: 15px; flex-shrink: 0; border-radius: 2px; }
  .flag-fallback { display: inline-flex; align-items: center; justify-content: center; color: var(--muted-foreground); }
  .mono { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }
  .ip-value { font-size: 14px; font-weight: 600; overflow-wrap: anywhere; }
  .ip-copy-btn, .cell-trigger, .checks-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    min-height: 32px;
    padding: 4px 6px;
    margin: -4px -6px;
    border-radius: 6px;
    color: var(--foreground);
    cursor: pointer;
    text-align: left;
    transition: background 120ms ease;
  }
  .ip-copy-btn:hover, .cell-trigger:hover, .checks-pill:hover { background: var(--muted); }
  .ip-copy-btn:focus-visible, .cell-trigger:focus-visible, .checks-pill:focus-visible {
    outline: 2px solid var(--ring); outline-offset: 2px;
  }
  .copy-icon { display: inline-flex; color: var(--muted-foreground); }
  .network-location, .location-sep { color: var(--muted-foreground); font-size: 12px; }
  .network-location { overflow-wrap: anywhere; }
  .cell-trigger, .checks-pill { font-size: 12px; font-weight: 500; }
  .checks-pill { color: var(--muted-foreground); }
  .checks-pill.passed { color: var(--success); }
  .checks-pill.warning { color: var(--warning); }
  .error { color: var(--destructive); }
  .mode-dot { width: 6px; height: 6px; border-radius: 50%; flex-shrink: 0; background: var(--muted-foreground); }
  .mode-dot.fakeip { background: var(--ring); }
  .mode-dot.realdns { background: var(--success); }
  .network-summary-card :global(.chevron), .network-summary-card :global(.host-icon) { color: var(--muted-foreground); flex-shrink: 0; }
  .truncate { overflow-wrap: anywhere; }
  .action-cell { margin-left: auto; flex-shrink: 0; }
  @media (max-width: 760px) {
    .network-summary-card { gap: 8px 20px; padding: 12px; }
    .ip-cell { flex-basis: 100%; }
  }
  @media (prefers-reduced-motion: reduce) {
    .ip-copy-btn, .cell-trigger, .checks-pill { transition: none; }
  }
</style>
