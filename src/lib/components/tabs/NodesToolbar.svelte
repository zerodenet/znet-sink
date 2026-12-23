<script lang="ts">
  import { Input } from '$lib/components/ui/input';
  import { onMount } from 'svelte';
  import { ArrowUpDown, EyeOff, Gauge, LoaderCircle, Square } from '@lucide/svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { Button } from '$lib/components/ui/button';
  import { nodesDisplayPreferences } from '$lib/components/tabs/nodes-display-preferences.svelte';

  type ViewMode = 'list' | 'grid';

  interface Props {
    selectedGroup: string | null;
    filteredCount: number;
    isCoreAvailable: boolean;
    searchQuery: string;
    viewMode: ViewMode;
    probing: boolean;
    canProbeAll: boolean;
    canSortByDelay: boolean;
    probeDisabledReason?: string | null;
    onSearchQueryChange: (value: string) => void;
    onViewModeChange: (mode: ViewMode) => void;
    onStopProbes?: () => void | Promise<void>;
    stoppingProbes?: boolean;
    onProbeAll?: () => void | Promise<void>;
  }

  let {
    selectedGroup,
    filteredCount,
    isCoreAvailable,
    searchQuery,
    viewMode,
    probing,
    canProbeAll,
    canSortByDelay,
    probeDisabledReason = null,
    onSearchQueryChange,
    onViewModeChange,
    onProbeAll,
    onStopProbes,
    stoppingProbes = false,
  }: Props = $props();

  const hideTimeout = $derived(nodesDisplayPreferences.hideTimeout);
  const sortByDelay = $derived(nodesDisplayPreferences.sortByDelay);

  onMount(() => {
    nodesDisplayPreferences.load();
  });
</script>

<div class="node-toolbar">
  <div class="toolbar-left">
    <span class="node-title">{selectedGroup || '全部节点'}</span>
    <span class="node-count">{filteredCount}</span>
    <span
      class="conn-badge {isCoreAvailable ? 'on' : 'off'}"
      title={isCoreAvailable ? '内核已就绪' : '内核未就绪，延迟与切换不可用'}
    >
      <span class="conn-dot"></span>
      {isCoreAvailable ? '已就绪' : '未就绪'}
    </span>
  </div>

  <div class="toolbar-right">
    <div class="search-wrap">
      <svg
        width="13"
        height="13"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        class="search-icon"
      >
        <circle cx="11" cy="11" r="8"></circle>
        <line x1="21" y1="21" x2="16.65" y2="16.65"></line>
      </svg>
      <Input
        value={searchQuery}
        oninput={(event) => onSearchQueryChange((event.currentTarget as HTMLInputElement).value)}
        onkeydown={(event) => { if (event.key === 'Escape' && searchQuery) { event.stopPropagation(); onSearchQueryChange(''); } }}
        placeholder={'搜索节点'}
        class="w-full pl-8 pr-7"
      />
      {#if searchQuery}
        <button
          data-slot="surface-button"
          type="button"
          class="search-clear"
          aria-label="清除搜索"
          title="清除搜索"
          onclick={() => onSearchQueryChange('')}
        >
          ×
        </button>
      {/if}
    </div>

    <div class="toolbar-actions">
      <Button
        class={hideTimeout ? 'toolbar-toggle-active' : ''}
        variant="outline"
        size="icon-sm"
        aria-pressed={hideTimeout}
        aria-label={hideTimeout ? '显示超时节点' : '隐藏超时节点'}
        title={hideTimeout ? '已隐藏超时/离线节点，点击恢复' : '隐藏超时/离线节点'}
        onclick={() => nodesDisplayPreferences.setHideTimeout(!hideTimeout)}
      >
        <EyeOff class="h-3.5 w-3.5" />
      </Button>

      {#if canSortByDelay}
        <Button
          class={sortByDelay ? 'toolbar-toggle-active' : ''}
          variant="outline"
          size="icon-sm"
          aria-pressed={sortByDelay}
          aria-label={sortByDelay ? '恢复节点配置顺序' : '按节点延迟排序'}
          title={sortByDelay ? '当前按延迟由快到慢展示（不改配置顺序），点击恢复' : '按延迟由快到慢排序（仅调整显示顺序）'}
          onclick={() => nodesDisplayPreferences.setSortByDelay(!sortByDelay)}
        >
          <ArrowUpDown class="h-3.5 w-3.5" />
        </Button>
      {/if}

      <SegmentedControl.Root
        value={viewMode}
        onValueChange={(value) => onViewModeChange(value as ViewMode)}
        aria-label="节点显示方式"
      >
        <SegmentedControl.Item
          value="list"
          size="icon"
          title={'列表视图'}
          aria-label={'列表视图'}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
            <line x1="8" y1="6" x2="21" y2="6"></line>
            <line x1="8" y1="12" x2="21" y2="12"></line>
            <line x1="8" y1="18" x2="21" y2="18"></line>
            <line x1="3" y1="6" x2="3.01" y2="6"></line>
            <line x1="3" y1="12" x2="3.01" y2="12"></line>
            <line x1="3" y1="18" x2="3.01" y2="18"></line>
          </svg>
        </SegmentedControl.Item>
        <SegmentedControl.Item
          value="grid"
          size="icon"
          title={'网格视图'}
          aria-label={'网格视图'}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
            <rect x="3" y="3" width="7" height="7"></rect>
            <rect x="14" y="3" width="7" height="7"></rect>
            <rect x="3" y="14" width="7" height="7"></rect>
            <rect x="14" y="14" width="7" height="7"></rect>
          </svg>
        </SegmentedControl.Item>
      </SegmentedControl.Root>

      {#if onProbeAll || onStopProbes}
        <Button
          class="probe-action {probing ? 'probe-action-running' : 'probe-action-idle'}"
          variant="outline"
          size="icon-sm"
          onclick={probing ? onStopProbes : onProbeAll}
          disabled={probing ? stoppingProbes || !onStopProbes : !canProbeAll}
          aria-label={stoppingProbes ? '正在停止节点测速' : probing ? '停止全部节点测速' : '测试全部节点延迟'}
          title={probing
            ? '停止批量测速'
            : probeDisabledReason ?? '测速当前列表（' + filteredCount + ' 个节点）'}
        >
          {#if stoppingProbes}
            <LoaderCircle class="animate-spin" />
          {:else if probing}
            <Square />
          {:else}
            <Gauge />
          {/if}
        </Button>
      {/if}
    </div>
  </div>
</div>

<style>
  .node-toolbar {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    grid-template-areas: 'identity controls';
    align-items: center;
    gap: 8px 14px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
    min-width: 0;
  }

  .toolbar-left {
    grid-area: identity;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .toolbar-right {
    grid-area: controls;
    display: grid;
    grid-template-columns: minmax(120px, 1fr) max-content;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .toolbar-actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
    min-width: 0;
    flex-wrap: nowrap;
  }

  .node-title {
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .node-count {
    font-size: 11px;
    font-weight: 600;
    font-family: var(--font-mono);
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--muted);
    color: var(--muted-foreground);
  }

  .conn-badge {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 20px;
    padding: 0 8px;
    border-radius: 4px;
    font-size: 10.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
  }

  .conn-badge.on {
    background: rgba(34, 197, 94, 0.1);
    color: #16a34a;
  }

  .conn-badge.off {
    background: rgba(245, 158, 11, 0.1);
    color: #d97706;
  }

  :global(.dark) .conn-badge.on {
    background: rgba(74, 222, 128, 0.1);
    color: #4ade80;
  }

  :global(.dark) .conn-badge.off {
    background: rgba(251, 191, 36, 0.1);
    color: #fbbf24;
  }

  .conn-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: currentColor;
    flex-shrink: 0;
  }

  .conn-badge.on .conn-dot {
    box-shadow: 0 0 0 2px rgba(34, 197, 94, 0.18);
  }

  .search-wrap {
    position: relative;
    display: flex;
    align-items: center;
    width: 100%;
    min-width: 0;
  }

  .search-icon {
    position: absolute;
    left: 8px;
    color: var(--muted-foreground);
    opacity: 0.65;
    pointer-events: none;
  }

  .search-clear {
    position: absolute;
    right: 6px;
    top: 50%;
    transform: translateY(-50%);
    width: 18px;
    height: 18px;
    border-radius: 999px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 13px;
    line-height: 1;
    color: var(--muted-foreground);
    cursor: pointer;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .search-clear:hover {
    background: var(--muted);
    color: var(--foreground);
  }

  :global(.toolbar-toggle-active) {
    color: var(--accent-foreground);
    border-color: color-mix(in srgb, var(--ring) 45%, var(--border));
    background: var(--accent);
  }

  :global(.probe-action svg) {
    width: 15px;
    height: 15px;
  }

  :global(.probe-action-idle) {
    color: var(--accent-foreground);
    border-color: color-mix(in srgb, var(--ring) 36%, var(--border));
    background: color-mix(in srgb, var(--accent) 55%, var(--card));
  }

  :global(.probe-action-idle:hover:not(:disabled)) {
    border-color: color-mix(in srgb, var(--ring) 55%, var(--border));
    background: color-mix(in srgb, var(--accent) 85%, var(--card));
  }

  :global(.probe-action-running) {
    color: var(--destructive);
    border-color: color-mix(in srgb, var(--destructive) 36%, var(--border));
    background: color-mix(in srgb, var(--destructive) 8%, var(--card));
  }

  @container (max-width: 660px) {
    .node-toolbar {
      grid-template-columns: minmax(0, 1fr);
      grid-template-areas:
        'identity'
        'controls';
    }
  }

  @container (max-width: 430px) {
    .toolbar-right {
      grid-template-columns: minmax(0, 1fr);
    }

    .toolbar-actions {
      justify-content: flex-start;
    }
  }
</style>
