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
    parseNodeName,
  } from '$lib/services/node-utils';

  interface Props {
    node: ProxyNode;
    now?: number;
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
    now = Date.now(),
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
  const probeTimeState = $derived(getProbeTimeStyle(node.lastProbeAt, now));
  const actualTarget = $derived(
    node.actualTarget && node.actualTarget !== node.tag
      ? parseNodeName(node.actualTarget)
      : null,
  );
</script>

<div
  class="grid-card-wrap"
  role="listitem"
>
  <button data-slot="surface-button"
    class="grid-card {isActive ? 'active' : ''} {isSwitching ? 'switching' : ''}"
    class:device-card={node.protocol.toLowerCase() === 'wireguard'}
    class:read-only={readOnly}
    class:has-probe={Boolean(onProbeNode)}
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

    <div class="grid-card-meta">
      <WireGuardEndpointSummary {node} />
      <div class="grid-badges">
        <span class="proto-label" title={protocolStyle.label}>{getGroupKindStyle(node.protocol)?.label ?? protocolStyle.label}</span>
        {#each chips as chip (chip.key)}
          <span class="attr-chip tone-{chip.tone}" title={chip.title}>{chip.label}</span>
        {/each}
      </div>
      {#if actualTarget}
        <span class="actual-target" title={`出口 ${node.actualTarget}`}>
          <span class="actual-target-label">出口</span>
          {#if actualTarget.flagCode}
            <span
              class="actual-target-flag fi fi-{actualTarget.flagCode.toLowerCase()}"
              role="img"
              aria-label="国旗 {actualTarget.flagCode}"
            ></span>
          {:else if actualTarget.emoji}
            <span class="actual-target-emoji">{actualTarget.emoji}</span>
          {/if}
          <span class="actual-target-name">{actualTarget.cleanName}</span>
        </span>
      {/if}
    </div>

    <div class="grid-card-footer-spacer" aria-hidden="true"></div>
  </button>

  <div
    class="grid-history-trigger"
    role="presentation"
    onmouseenter={(event) => onShowPopover(event, node)}
    onmouseleave={() => onHidePopover()}
  >
    {#if node.lastProbeAt}
      <span class="grid-probe-time" style="color: {probeTimeState.color};">{probeTimeState.label}</span>
    {/if}
    <div class="grid-card-result">
      {#if isSwitching}
        <span class="grid-spin">⟳</span>
      {:else}
        <span
          class="grid-delay"
          data-delay-level={delayState.level}
          style="color: {delayState.color};"
          title={delayState.level === 'dead' ? '上次测速失败' : undefined}
        >
          {formatDelay(node.delay, node.alive)}{#if node.delay > 0 && node.delay < 1000}<span class="grid-delay-unit">ms</span>{/if}
          {#if delayState.grade && delayState.grade !== '—'}<span class="grid-delay-grade">{delayState.grade}</span>{/if}
        </span>
      {/if}
    </div>
  </div>

  {#if onProbeNode}
    <Button
      variant="ghost"
      size="icon-xs"
      class="grid-probe-btn"
      onclick={() => onProbeNode?.(node)}
      onmouseenter={() => onHidePopover(0)}
      disabled={probeDisabled || isProbing || probingAll}
      title={/^url[_-]?test$/i.test(node.protocol) ? '刷新整个自动组' : '测试延迟'}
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
  .actual-target {
    display: flex;
    align-items: center;
    gap: 3px;
    min-width: 0;
    height: 16px;
    font-size: 10.5px;
    font-weight: 500;
    line-height: 16px;
    color: var(--muted-foreground);
  }

  .actual-target-label {
    flex-shrink: 0;
  }

  .actual-target-flag {
    display: inline-block;
    width: 13px;
    height: 9.75px;
    border-radius: 1.5px;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--border) 82%, transparent);
    overflow: hidden;
    flex-shrink: 0;
  }

  .actual-target-emoji {
    flex-shrink: 0;
    font-family: "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
  }

  .actual-target-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .grid-card-wrap {
    position: relative;
    height: 104px;
    min-width: 0;
  }

  .grid-card {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: 22px minmax(0, 1fr) 18px;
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
    min-width: 0;
  }

  .has-probe .grid-card-header {
    padding-right: 20px;
  }

  .grid-card-footer-spacer {
    height: 18px;
    flex-shrink: 0;
  }

  .grid-history-trigger {
    position: absolute;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    /* Match the button’s 1px border and 12px inline padding. */
    inset-inline: 13px;
    bottom: 9px;
    z-index: 1;
    pointer-events: auto;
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

  .grid-card-meta {
    display: grid;
    align-content: center;
    gap: 3px;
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

  .grid-card-result {
    display: flex;
    align-items: center;
    margin-left: auto;
    flex-shrink: 0;
    white-space: nowrap;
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

  .grid-probe-time {
    font-size: 10px;
    font-weight: 500;
    opacity: 0.78;
    line-height: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
