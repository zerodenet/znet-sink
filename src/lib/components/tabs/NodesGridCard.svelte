<script lang="ts">
  import { Check, LoaderCircle, RefreshCw } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import type { ProxyNode } from '$lib/types/protocol';
  import WireGuardEndpointSummary from './WireGuardEndpointSummary.svelte';
  import {
    formatDelay,
    getNodeChips,
    getProtocolStyle,
    gradeDelay,
    getProbeTimeStyle,
    getGroupKindStyle,
  } from '$lib/services/node-utils';

  interface Props {
    node: ProxyNode;
    isActive: boolean;
    isSwitching: boolean;
    isProbing: boolean;
    probingAll: boolean;
    probeDisabled: boolean;
    selectDisabled: boolean;
    selectionHint?: string;
    readOnly?: boolean;
    onSelectNode: (node: ProxyNode) => void | Promise<void>;
    onProbeNode?: (node: ProxyNode) => void | Promise<void>;
    onShowPopover: (event: MouseEvent, node: ProxyNode) => void;
    onHidePopover: (delay?: number) => void;
  }

  let {
    node,
    isActive,
    isSwitching,
    isProbing,
    probingAll,
    probeDisabled,
    selectDisabled,
    selectionHint,
    readOnly = false,
    onSelectNode,
    onProbeNode,
    onShowPopover,
    onHidePopover,
  }: Props = $props();

  const delayState = $derived(gradeDelay(node.delay, node.alive));
  const protocolStyle = $derived(getProtocolStyle(node.protocol));
  const chips = $derived(getNodeChips(node));
  const probeTimeState = $derived(getProbeTimeStyle(node.lastProbeAt));
</script>

<div
  class="grid-card-wrap"
  role="listitem"
>
  <button data-slot="surface-button"
    class="grid-card {isActive ? 'active' : ''} {isSwitching ? 'switching' : ''}"
    class:device-card={node.protocol.toLowerCase() === 'wireguard'}
    class:read-only={readOnly}
    title={selectionHint}
    onclick={() => onSelectNode(node)}
    disabled={selectDisabled}
  >
    <div class="grid-card-header">
      {#if isActive}
        <span class="grid-check" aria-hidden="true">
          <Check />
        </span>
      {/if}
      <span title={node.cleanName || node.name} class="grid-card-name {isActive ? 'grid-card-name-active' : ''}">
        {#if node.flagCode}
          <span
            class="node-country-flag fi fi-{node.flagCode.toLowerCase()}"
            role="img"
            title="国旗 {node.flagCode}"
            aria-label="国旗 {node.flagCode}"
          ></span>
        {:else if node.emoji}
          <span class="node-emoji">{node.emoji}</span>
        {/if}
        {node.cleanName || node.name}
      </span>
    </div>

    <WireGuardEndpointSummary {node} />

    <div class="grid-bottom">
      <div class="grid-badges">
        <span class="proto-label" title={protocolStyle.label}>{getGroupKindStyle(node.protocol)?.label ?? protocolStyle.label}</span>
        {#each chips as chip (chip.key)}
          <span class="attr-chip tone-{chip.tone}" title={chip.title}>{chip.label}</span>
        {/each}
      </div>

      <div
        class="grid-history-trigger"
        role="presentation"
        onmouseenter={(event) => onShowPopover(event, node)}
        onmouseleave={() => onHidePopover()}
      >
        <div class="grid-card-footer">
          {#if isSwitching}
            <span class="grid-spin">⟳</span>
          {:else}
            <span class="grid-delay" style="color: {delayState.color};">
              {formatDelay(node.delay)}{#if node.delay > 0 && node.delay < 1000}<span class="grid-delay-unit">ms</span>{/if}
              {#if delayState.grade && delayState.grade !== '—'}<span class="grid-delay-grade">{delayState.grade}</span>{/if}
            </span>
          {/if}
        </div>

        <span
          class="grid-probe-time"
          class:layout-placeholder={!node.lastProbeAt}
          style="color: {probeTimeState.color};"
          aria-hidden={!node.lastProbeAt}
        >
          {#if node.lastProbeAt}{probeTimeState.label}{:else}&nbsp;{/if}
        </span>
      </div>
    </div>

  </button>

  {#if onProbeNode}
<Button
      variant="ghost"
      size="icon-xs"
      class="grid-probe-btn"
      onclick={() => onProbeNode?.(node)}
      onmouseenter={() => onHidePopover(0)}
      disabled={probeDisabled || isProbing || probingAll}
      title="测试延迟"
      aria-label="测试 {node.name} 延迟"
    >
      {#if isProbing}
        <LoaderCircle class="animate-spin" />
      {:else}
        <RefreshCw />
      {/if}
    </Button>
    {/if}
</div>

<style>
  .grid-card-wrap {
    position: relative;
    height: 104px;
    min-width: 0;
  }

  .grid-card {
    display: flex;
    flex-direction: column;
    gap: 3px;
    width: 100%;
    height: 100%;
    padding: 8px 12px;
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 9px;
    cursor: pointer;
    text-align: left;
    transition: background 0.12s ease, border-color 0.14s ease;
    position: relative;
    overflow: hidden;
  }

  .grid-card:hover {
    background: var(--surface);
    border-color: color-mix(in srgb, var(--foreground) 16%, var(--border));
  }

  .grid-card.active {
    background: color-mix(in srgb, var(--accent) 55%, var(--card));
    border-color: color-mix(in srgb, var(--ring) 44%, var(--border));
  }

  .grid-card.switching {
    opacity: 0.5;
    pointer-events: none;
  }

  .grid-card:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .grid-card.device-card:disabled {
    opacity: 1;
    cursor: default;
  }
  .grid-card.read-only:disabled { opacity:1; cursor:default; }

  .grid-card-header {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 22px;
    padding-right: 20px;
  }

  .grid-card-name {
    font-size: 12px;
    font-weight: 600;
    color: var(--foreground);
    line-height: 1.25;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: 1;
    min-width: 0;
  }

  .grid-card-name-active {
    color: var(--accent-foreground);
  }

  .node-country-flag {
    display: inline-block;
    width: 18px;
    height: 13.5px;
    margin-right: 4px;
    border-radius: 2px;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--border) 82%, transparent);
    vertical-align: -2px;
    overflow: hidden;
    flex-shrink: 0;
  }

  .node-emoji {
    margin-right: 2px;
    font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  }

  .grid-check {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 15px;
    height: 15px;
    border-radius: 50%;
    background: var(--ring);
    color: #ffffff;
    flex-shrink: 0;
  }

  .grid-check :global(svg) {
    width: 9px;
    height: 9px;
    stroke-width: 2.5;
  }

  .grid-bottom {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 8px;
    margin-top: auto;
    min-width: 0;
  }

  .grid-badges {
    display: flex;
    align-items: center;
    gap: 2px 4px;
    flex-wrap: wrap;
    min-height: 18px;
    min-width: 0;
  }

  .proto-label {
    display: block;
    white-space: nowrap;
    height: 18px;
    padding: 0 6px;
    border-radius: 4px;
    background: var(--muted);
    border: 1px solid color-mix(in srgb, var(--border) 78%, transparent);
    color: var(--muted-foreground);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.03em;
    text-transform: uppercase;
    line-height: 16px;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .attr-chip {
    display: block;
    white-space: nowrap;
    height: 18px;
    padding: 0 6px;
    border-radius: 999px;
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.01em;
    line-height: 18px;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .attr-chip.tone-success {
    background: rgba(34, 197, 94, 0.1);
    color: #16a34a;
  }

  .attr-chip.tone-accent {
    background: var(--accent);
    color: var(--accent-foreground);
  }

  .attr-chip.tone-warning {
    background: rgba(245, 158, 11, 0.1);
    color: #d97706;
  }

  .attr-chip.tone-muted {
    background: var(--muted);
    color: var(--muted-foreground);
  }

  :global(.dark) .attr-chip.tone-success {
    color: #4ade80;
  }

  :global(.dark) .attr-chip.tone-warning {
    color: #fbbf24;
  }

  .grid-history-trigger {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 3px;
    flex-shrink: 0;
  }

  .grid-card-footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    min-height: 16px;
  }

  .grid-delay {
    display: inline-flex;
    align-items: baseline;
    font-size: 12.5px;
    font-weight: 700;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    line-height: 1;
  }

  .grid-delay-unit {
    font-size: 10px;
    font-weight: 600;
    opacity: 0.8;
    margin-left: 2px;
  }

  .grid-delay-grade {
    font-size: 10px;
    font-weight: 600;
    opacity: 0.84;
    margin-left: 3px;
  }

  .grid-special-copy {
    color: var(--muted-foreground);
    font-size: 10px;
    line-height: 1.35;
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .layout-placeholder {
    visibility: hidden;
  }

  .grid-probe-time {
    font-size: 10px;
    font-weight: 500;
    opacity: 0.78;
    line-height: 1;
    text-align: right;
  }

  .grid-spin {
    font-size: 12px;
    color: var(--muted-foreground);
    animation: spin 0.8s linear infinite;
  }

  :global(.grid-probe-btn) {
    position: absolute;
    top: 6px;
    right: 6px;
    z-index: 3;
  }

  @keyframes spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }
</style>
