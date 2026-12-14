<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { Popover } from 'bits-ui';
  import * as Dialog from '$lib/components/ui/dialog';
  import { revealItemInDir } from '$lib/services/platform';
  import { mobilePlatform } from '$lib/features/mobile/platform.svelte';
  import FlowCloseWorkspace from './FlowCloseWorkspace.svelte';
  import ConnectionExportDialog from '$lib/components/mobile/ConnectionExportDialog.svelte';
  import type { ConnectionHistorySummary, DebugFrameQuery } from '$lib/types/debug';
  import { historyHeadReplacesWindow } from '$lib/services/connection-history-window';
  import ConnectionHistoryCoverage from '$lib/components/ConnectionHistoryCoverage.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import {
    getAppErrorMessage,
    getGuiDebugFrames,
    handleAppError,
  } from '$lib/services/core';
  import { connectionObservations } from '$lib/features/observations/connections.svelte';
  import { setDetailStreams } from '$lib/features/observations/overview-digest.svelte';
  import { coreEvents } from '$lib/services/core-events.svelte';
  import { store } from '$lib/services/store.svelte';
  import { buildConnectionView, connectionLifecycleKey, type DisplayConnection } from '$lib/services/connection-view';
  import { aggregateLanDevices } from '$lib/services/lan-devices';
  import {
    buildPersistedConnectionHistory,
    type PersistedConnection,
  } from '$lib/services/connection-history';
  import { success as showSuccessToast } from '$lib/services/toast.svelte';
  import ActionConfirmDialog from '$lib/components/ActionConfirmDialog.svelte';
  import ConnectionDetailsDrawer from '$lib/components/ConnectionDetailsDrawer.svelte';
  import * as Segmented from '$lib/components/AppSegmentedControl';
  import * as Tabs from '$lib/components/AppTabs';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { ClearableSelect } from '$lib/components/ui/select';
  import { Spinner } from '$lib/components/ui/Spinner';
  import {
    CircleX,
    Download,
    FolderOpen,
    Info,
    MoreHorizontal,
    Pause,
    Play,
    RotateCcw,
    Search,
    SlidersHorizontal,
    Trash2,
  } from '@lucide/svelte';

  const HISTORY_SCOPE = 'connection-history';
  const HISTORY_BATCH_SIZE = 50;
  const HISTORY_LIMIT = 10_000;
  const LIVE_RENDER_LIMIT = 200;

  let metricMode = $state('rate');
  const instanceId = $props.id();
  let activeTab = $state<'live' | 'history' | 'devices'>('live');
  let searchQuery = $state('');
  let protocolFilter = $state('all');
  let outboundFilter = $state('all');
  let resultFilter = $state('all');
  let capturedAfter = $state('');
  let capturedBefore = $state('');
  let historySummary = $state<ConnectionHistorySummary | undefined>();
  let exporting = $state(false);
  let exportPath = $state('');
  let nativeExportOpen = $state(false);
  let nativeExportQuery = $state.raw<DebugFrameQuery | null>(null);
  let nativeExportSource = $state<'completed-history' | 'active'>('completed-history');
  const nativeExport = $derived(mobilePlatform.runtimePlatform !== 'desktop');
  let filtersOpen = $state(false);
  let actionsOpen = $state(false);

  let livePaused = $state(false);
  let pausedSnapshot = $state<DisplayConnection[]>([]);
  let pausedChangedFlowIds = $state<Set<string>>(new Set());

  let historyItems = $state<PersistedConnection[]>([]);
  let historyBeforeId = $state<number | undefined>(undefined);
  let historyHasMore = $state(false);
  let historyLoading = $state(true);
  let historyLoadingMore = $state(false);
  let historyError = $state<string | null>(null);
  let historyPaused = $state(false);
  const paused = $derived(activeTab === 'live' ? livePaused : historyPaused);
  let historyPendingEvents = $state(0);
  let latestObservedHistoryKey = '';
  let historyFilterSignature = '';
  let historyRequestGeneration = 0;
  let historyScrollElement = $state<HTMLDivElement>();
  let historySyncInFlight = false;
  let historySyncQueued = false;
  let historySyncTimer: ReturnType<typeof setTimeout> | null = null;

  let selectedKey = $state<string | null>(null);
  let closeWorkspace = $state<{prefill:(initialSearch:string)=>void;begin:(from?:'list'|'legacy-row')=>void}>();
  let clearHistoryConfirm = $state(false);
  let clearingHistory = $state(false);
  let now = $state(Date.now());

  const liveView = $derived(buildConnectionView({
    activeSnapshot: [],
    recentSnapshot: [],
    activeEvents: connectionObservations.activeConnections,
    recentEvents: [],
    limit: 500,
  }).active);

  const historyView = $derived(buildConnectionView({
    activeSnapshot: [],
    recentSnapshot: historyItems,
    activeEvents: [],
    recentEvents: [],
    limit: HISTORY_LIMIT,
  }).recent);

  const liveSource = $derived(livePaused ? pausedSnapshot : liveView);
  const currentSource = $derived(activeTab === 'history' ? historyView : liveSource);
  const lanDevices = $derived(aggregateLanDevices(liveSource));
  const filteredLanDevices = $derived.by(() => {
    const query = searchQuery.trim().toLowerCase();
    if (!query) return lanDevices;
    return lanDevices.filter((device) =>
      (device.mac && device.mac.includes(query))
      || device.ips.some((ip) => ip.toLowerCase().includes(query)),
    );
  });

  function connectionKey(connection: DisplayConnection): string {
    const lifetime = connection.startedAtUnixMs
      ?? connection.endedAtUnixMs
      ?? connection.eventOccurredAtUnixMs
      ?? 0;
    return `${connection.origin}:${connection.coreInstanceId ?? 'unknown'}:${connection.flowId}:${lifetime}`;
  }

  const selectedConnection = $derived(
    [...liveSource, ...historyView].find((connection) => connectionKey(connection) === selectedKey) ?? null,
  );
  const closeAction = $derived(store.interactionSurface.actions.get('core.flow.close'));
  const canCloseConnections = $derived(closeAction?.operable ?? true);
  const closeUnavailableReason = $derived.by(() => {
    if (canCloseConnections) return undefined;
    if (closeAction?.reason === 'hidden in lite mode') return '连接终止仅在专业模式下可用。';
    return '当前内核未声明连接终止能力；请更新内核后刷新能力信息。';
  });

  const protocolOptions = $derived.by(() => {
    const values = new Set(currentSource.map((connection) => connection.protocol).filter(Boolean));
    if (protocolFilter !== 'all') values.add(protocolFilter);
    return [...values].sort();
  });

  const outboundOptions = $derived.by(() => {
    const values = new Set(currentSource
      .map((connection) => connection.outboundTag)
      .filter((value): value is string => Boolean(value)));
    if (outboundFilter !== 'all') values.add(outboundFilter);
    return [...values].sort();
  });

  const resultOptions = $derived.by(() => {
    const values = new Set(historyView
      .map((connection) => connection.outcome ?? connection.closeReason)
      .filter((value): value is string => Boolean(value)));
    if (resultFilter !== 'all') values.add(resultFilter);
    return [...values].sort();
  });

  const structuredFilterCount = $derived(
    Number(protocolFilter !== 'all')
      + Number(outboundFilter !== 'all')
      + Number(activeTab === 'history' && resultFilter !== 'all')
      + Number(!nativeExport && activeTab === 'history' && Boolean(capturedAfter || capturedBefore)),
  );

  function hasText(value: unknown): value is string {
    return typeof value === 'string' && value.trim().length > 0 && value !== '-';
  }

  function isNumber(value: unknown): value is number {
    return typeof value === 'number' && Number.isFinite(value);
  }

  function matchesFilters(connection: DisplayConnection): boolean {
    if (protocolFilter !== 'all' && connection.protocol !== protocolFilter) return false;
    if (outboundFilter !== 'all' && connection.outboundTag !== outboundFilter) return false;
    if (
      activeTab === 'history'
      && resultFilter !== 'all'
      && connection.outcome !== resultFilter
      && connection.closeReason !== resultFilter
    ) return false;

    const query = searchQuery.trim().toLowerCase();
    if (!query) return true;
    return [
      connection.destination,
      connection.source,
      connection.sourceMac,
      connection.flowId,
      connection.policyTag,
      connection.outboundTag,
      connection.processName,
      connection.processPath,
      connection.processUid !== undefined ? String(connection.processUid) : undefined,
      connection.matchedRule,
      connection.remoteDestination,
      connection.eventType,
      ...connection.selectionChain,
      ...connection.relayChain,
    ].some((value) => hasText(value) && value.toLowerCase().includes(query));
  }

  // History filters run over the complete stored record before pagination.
  // A second display-only search would hide matching failure/network fields.
  const filteredConnections = $derived(activeTab === 'history' ? historyView : currentSource.filter(matchesFilters));
  const visibleConnections = $derived(
    activeTab === 'live'
      ? filteredConnections.slice(0, LIVE_RENDER_LIMIT)
      : filteredConnections,
  );
  const pendingLiveChanges = $derived(livePaused ? pausedChangedFlowIds.size : 0);

  function resetStructuredFilters() {
    protocolFilter = 'all';
    outboundFilter = 'all';
    resultFilter = 'all';
    if (!nativeExport) {
      capturedAfter = '';
      capturedBefore = '';
    }
  }

  function historySignature(): string {
    return JSON.stringify([
      searchQuery.trim(),
      protocolFilter,
      outboundFilter,
      resultFilter, capturedAfter, capturedBefore,
    ]);
  }

  function resetHistory() {
    historyRequestGeneration += 1;
    historyItems = [];
    historyBeforeId = undefined;
    historyHasMore = false;
    historyPendingEvents = 0;
    historyError = null;
    historySummary = undefined;
    if (selectedKey?.startsWith('recent:')) selectedKey = null;
  }

  function toggleLivePause() {
    if (livePaused) {
      livePaused = false;
      pausedSnapshot = [];
      pausedChangedFlowIds = new Set();
      return;
    }
    pausedSnapshot = liveView.map((connection) => ({ ...connection }));
    pausedChangedFlowIds = new Set();
    connectionObservations.drainDeltas();
    livePaused = true;
  }

  function toggleHistoryPause() {
    historyPaused = !historyPaused;
    if (!historyPaused && historyPendingEvents > 0) scheduleHistoryHeadSync(0);
  }

  const persistedConnectionKey = connectionLifecycleKey;

  function historyQuery(): DebugFrameQuery {
    const after = capturedAfter ? new Date(capturedAfter).getTime() : undefined;
    const before = capturedBefore ? new Date(capturedBefore).getTime() + 59_999 : undefined;
    if ((after !== undefined && !Number.isFinite(after)) || (before !== undefined && !Number.isFinite(before))
      || (after !== undefined && before !== undefined && after > before)) {
      throw new Error('请选择有效的记录时间范围');
    }
    return {
      frameType: HISTORY_SCOPE,
      search: searchQuery.trim() || undefined,
      protocol: protocolFilter === 'all' ? undefined : protocolFilter,
      outbound: outboundFilter === 'all' ? undefined : outboundFilter,
      outcome: resultFilter === 'all' ? undefined : resultFilter,
      capturedAfterMs: after,
      capturedBeforeMs: before,
    };
  }

  async function exportHistory() {
    if (exporting) return;
    if (nativeExport) {
      try { nativeExportSource='completed-history'; nativeExportQuery = historyQuery(); nativeExportOpen = true; }
      catch(error) { handleAppError(error,'连接筛选无效'); }
      return;
    }
    exporting = true;
    try {
      const result = await invoke<{path: string; records: number}>('gui_connection_history_export', { query: historyQuery() });
      exportPath = result.path;
      showSuccessToast(`已导出 ${result.records} 条连接记录`);
    } catch (error) {
      handleAppError(error, '导出连接记录失败');
    } finally { exporting = false; }
  }

  function exportActive() {
    nativeExportSource='active';
    nativeExportQuery={search:searchQuery.trim()||undefined,protocol:protocolFilter==='all'?undefined:protocolFilter,outbound:outboundFilter==='all'?undefined:outboundFilter};
    nativeExportOpen=true;
  }

  async function revealExport() {
    try { await revealItemInDir(exportPath); }
    catch (error) { handleAppError(error, '无法打开导出位置'); }
  }

  function historyTimestamp(connection: PersistedConnection): number {
    return connection.endedAtUnixMs
      ?? connection.updatedAtUnixMs
      ?? connection.lastActivityAtUnixMs
      ?? connection.startedAtUnixMs
      ?? connection.eventOccurredAtUnixMs
      ?? 0;
  }

  function appendUniqueHistory(records: PersistedConnection[]) {
    const seen = new Set(historyItems.map(persistedConnectionKey));
    const additions = records.filter((record) => {
      const key = persistedConnectionKey(record);
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
    historyItems = [...historyItems, ...additions].slice(0, HISTORY_LIMIT);
  }

  function mergeHistoryHead(records: PersistedConnection[]) {
    const merged = new Map<string, PersistedConnection>();
    for (const record of historyItems) merged.set(persistedConnectionKey(record), record);
    for (const record of records) merged.set(persistedConnectionKey(record), record);
    historyItems = [...merged.values()]
      .sort((left, right) => historyTimestamp(right) - historyTimestamp(left))
      .slice(0, HISTORY_LIMIT);
  }

  async function loadHistory(reset = false) {
    if (reset) resetHistory();
    if (!reset && (!historyHasMore || historyLoading || historyLoadingMore)) return;

    const generation = ++historyRequestGeneration;
    const beforeId = reset ? undefined : historyBeforeId;
    const initial = reset || historyItems.length === 0;
    let shouldFillViewport = false;

    if (initial) historyLoading = true;
    else historyLoadingMore = true;
    historyError = null;

    try {
      const result = await getGuiDebugFrames({
        ...historyQuery(),
        limit: HISTORY_BATCH_SIZE,
        beforeId,
      });
      if (generation !== historyRequestGeneration) return;

      historySummary = result.history;
      const page = buildPersistedConnectionHistory(result.items, HISTORY_BATCH_SIZE);
      if (reset) historyItems = page;
      else appendUniqueHistory(page);

      historyBeforeId = result.items[0]?.id;
      historyHasMore = result.hasMore;
      historyPendingEvents = 0;

      await tick();
      shouldFillViewport = Boolean(
        activeTab === 'history'
          && historyHasMore
          && historyScrollElement
          && historyScrollElement.scrollHeight <= historyScrollElement.clientHeight + 80,
      );
    } catch (error) {
      if (generation !== historyRequestGeneration) return;
      historyError = getAppErrorMessage(error, '读取连接记录失败');
    } finally {
      if (generation === historyRequestGeneration) {
        historyLoading = false;
        historyLoadingMore = false;
      }
    }

    if (shouldFillViewport && generation === historyRequestGeneration) {
      void loadHistory(false);
    }
  }

  async function refreshHistory() {
    historyScrollElement?.scrollTo({ top: 0 });
    await loadHistory(true);
  }

  function scheduleHistoryHeadSync(delay = 120) {
    if (historyPaused || activeTab !== 'history') return;
    if (historySyncTimer) clearTimeout(historySyncTimer);
    historySyncTimer = setTimeout(() => {
      historySyncTimer = null;
      void syncHistoryHead();
    }, delay);
  }

  async function syncHistoryHead() {
    if (historyPaused || activeTab !== 'history') return;
    if (historySyncInFlight || historyLoading || historyLoadingMore || clearingHistory) {
      historySyncQueued = true;
      return;
    }

    historySyncInFlight = true;
    historySyncQueued = false;
    const generation = historyRequestGeneration;
    const requestedSignature = historySignature();
    const scrollElement = historyScrollElement;
    const previousHeight = scrollElement?.scrollHeight ?? 0;
    const previousTop = scrollElement?.scrollTop ?? 0;
    const wasAtTop = previousTop <= 12;

    try {
      const result = await getGuiDebugFrames({
        ...historyQuery(),
        limit: HISTORY_BATCH_SIZE,
      });
      if (generation !== historyRequestGeneration || requestedSignature !== historySignature()) return;

      historySummary = result.history;
      const head = buildPersistedConnectionHistory(result.items, HISTORY_BATCH_SIZE);
      if (historyHeadReplacesWindow(historyItems, head, result.hasMore)) {
        // Do not skip an unobserved middle page after a burst or long pause.
        historyItems = head;
        historyBeforeId = result.items[0]?.id;
        historyHasMore = result.hasMore;
      } else {
        mergeHistoryHead(head);
      }
      if (historyBeforeId === undefined) {
        historyBeforeId = result.items[0]?.id;
        historyHasMore = result.hasMore;
      }
      historyPendingEvents = 0;
      historyError = null;

      await tick();
      if (scrollElement) {
        if (wasAtTop) scrollElement.scrollTop = 0;
        else scrollElement.scrollTop = previousTop + Math.max(0, scrollElement.scrollHeight - previousHeight);
      }
    } catch (error) {
      if (generation === historyRequestGeneration) {
        historyError = getAppErrorMessage(error, '更新连接记录失败');
      }
    } finally {
      historySyncInFlight = false;
      if (historySyncQueued && !historyPaused && activeTab === 'history') {
        historySyncQueued = false;
        scheduleHistoryHeadSync(0);
      }
    }
  }

  function infiniteHistory(node: HTMLElement) {
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting && activeTab === 'history') void loadHistory(false);
      },
      { rootMargin: '240px 0px' },
    );
    observer.observe(node);
    return {
      destroy() {
        observer.disconnect();
      },
    };
  }

  async function clearHistory() {
    if (clearingHistory) return;
    clearingHistory = true;
    try {
      await invoke('gui_debug_clear', { scope: HISTORY_SCOPE });
      clearHistoryConfirm = false;
      await refreshHistory();
      showSuccessToast('连接记录已清空');
    } catch (error) {
      handleAppError(error, '清空连接记录失败');
    } finally {
      clearingHistory = false;
    }
  }

  function eventStatusLabel(): string {
    switch (coreEvents.status) {
      case 'subscribed': return '事件流正常';
      case 'reconnecting': return '事件流重连中';
      case 'offline': return '内核离线';
      case 'error': return '事件流异常';
      default: return '等待事件流';
    }
  }

  function eventStatusClass(): string {
    switch (coreEvents.status) {
      case 'subscribed': return 'text-success';
      case 'reconnecting':
      case 'offline': return 'text-warning';
      case 'error': return 'text-destructive';
      default: return 'text-muted-foreground';
    }
  }

  function sourceLabel(connection: DisplayConnection): string {
    if (hasText(connection.processName)) return connection.processName;
    if (hasText(connection.source)) return connection.source;
    if (hasText(connection.inboundTag)) return `入口 ${connection.inboundTag}`;
    return '来源未提供';
  }

  function formatBytes(bytes: number): string {
    if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(2)} GB`;
    if (bytes >= 1_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`;
    if (bytes >= 1_000) return `${(bytes / 1_000).toFixed(0)} KB`;
    return `${bytes} B`;
  }

  function listMetric(connection: DisplayConnection, direction: 'up' | 'down'): string {
    const rate = direction === 'up'
      ? connection.throughputUpBps
      : connection.throughputDownBps;
    if (connection.origin === 'active' && isNumber(rate)) return `${formatBytes(rate)}/s`;
    return formatBytes(direction === 'up' ? connection.bytesUp : connection.bytesDown);
  }

  function formatDuration(connection: DisplayConnection): string {
    const end = connection.origin === 'active' ? now : connection.endedAtUnixMs;
    const elapsed = connection.durationMs ?? (
      end !== undefined && connection.startedAtUnixMs !== undefined
        ? Math.max(0, end - connection.startedAtUnixMs) : undefined
    );
    if (elapsed === undefined) return '时长未提供';
    const seconds = Math.floor(elapsed / 1_000);
    if (seconds < 60) return `${seconds}s`;
    const minutes = Math.floor(seconds / 60);
    if (minutes < 60) return `${minutes}m ${seconds % 60}s`;
    return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
  }

  function formatTimestamp(connection: DisplayConnection, timestamp = connection.origin === 'active'
    ? connection.startedAtUnixMs
    : connection.endedAtUnixMs ?? connection.eventOccurredAtUnixMs): string {
    if (!timestamp) return '时间未提供';
    return new Date(timestamp).toLocaleString('zh-CN', {
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hour12: false,
    });
  }

  function openDetails(connection: DisplayConnection) {
    selectedKey = connectionKey(connection);
  }

  function requestSingleTerminate(connection: DisplayConnection) {
    selectedKey = null;
    closeWorkspace?.prefill(String(connection.flowId ?? connection.destination ?? ''));
    closeWorkspace?.begin('legacy-row');
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    actionsOpen = false;
    if (nativeExport) filtersOpen = false;
  }

  $effect(() => {
    const currentTab = activeTab;
    actionsOpen = false;
    filtersOpen = false;
    if (currentTab === 'history' && !historyPaused && historyPendingEvents > 0) {
      scheduleHistoryHeadSync(0);
    }
  });

  $effect(() => {
    if (activeTab !== 'history') return;
    const signature = historySignature();
    if (signature === historyFilterSignature) return;
    historyFilterSignature = signature;

    const timer = window.setTimeout(() => {
      void refreshHistory();
    }, 250);
    return () => window.clearTimeout(timer);
  });

  $effect(() => {
    const latest = connectionObservations.connectionHistory[0];
    const key = latest
      ? `${latest.flowId}:${latest.startedAtUnixMs ?? ''}:${latest.endedAtUnixMs ?? ''}`
      : '';
    if (!key || key === latestObservedHistoryKey) return;
    latestObservedHistoryKey = key;
    historyPendingEvents += 1;
    if (!historyPaused && activeTab === 'history') scheduleHistoryHeadSync();
  });

  $effect(() => {
    const deltaSeq = connectionObservations.deltaSeq;
    void deltaSeq;
    const deltas = connectionObservations.drainDeltas();
    if (!livePaused || deltas.length === 0) return;

    const nextChangedFlowIds = new Set(pausedChangedFlowIds);
    for (const delta of deltas) {
      if (delta.type === 'snapshot') continue;
      nextChangedFlowIds.add(delta.connection.flowId);
    }
    if (nextChangedFlowIds.size !== pausedChangedFlowIds.size) {
      pausedChangedFlowIds = nextChangedFlowIds;
    }
  });

  onMount(() => {
    void setDetailStreams({ connections: true });
    historyFilterSignature = historySignature();
    void loadHistory(true);
    void store.refreshInteractionSurface();
    const clock = window.setInterval(() => {
      if (document.visibilityState !== 'hidden') now = Date.now();
    }, 1_000);
    return () => {
      void setDetailStreams({ connections: false });
      historyRequestGeneration += 1;
      window.clearInterval(clock);
      if (historySyncTimer) clearTimeout(historySyncTimer);
    };
  });
</script>

{#snippet filterFields()}
      <ClearableSelect
        bind:value={protocolFilter}
        class="w-full sm:w-[142px]"
        ariaLabel="按协议过滤"
        clearLabel="清除协议筛选"
        options={[
          { value: 'all', label: '全部协议' },
          ...protocolOptions.map((protocol) => ({ value: protocol, label: protocol.toUpperCase() })),
        ]}
      />

      <ClearableSelect
        bind:value={outboundFilter}
        class="w-full sm:w-[160px]"
        ariaLabel="按出口过滤"
        clearLabel="清除出口筛选"
        options={[
          { value: 'all', label: '全部出口' },
          ...outboundOptions.map((outbound) => ({ value: outbound, label: outbound })),
        ]}
      />

      {#if activeTab === 'history'}
        <ClearableSelect
          bind:value={resultFilter}
          class="w-full sm:w-[150px]"
          ariaLabel="按结果过滤"
          clearLabel="清除结果筛选"
          options={[
            { value: 'all', label: '全部结果' },
            ...resultOptions.map((result) => ({ value: result, label: result })),
          ]}
        />
      {/if}

  {#if structuredFilterCount > 0}
    <Button variant="ghost" size="icon-sm" title="重置筛选" aria-label="重置筛选" onclick={resetStructuredFilters}>
      <RotateCcw />
    </Button>
  {/if}
{/snippet}

{#snippet timeFields()}
      <label class="min-w-0 text-[10.5px] text-muted-foreground">记录时间从
        <Input type="datetime-local" class="mt-1 w-full" aria-label="记录开始时间" bind:value={capturedAfter} />
      </label>
      <label class="min-w-0 text-[10.5px] text-muted-foreground">至
        <Input type="datetime-local" class="mt-1 w-full" aria-label="记录结束时间" bind:value={capturedBefore} />
      </label>
{/snippet}

{#snippet historyTail()}
        <div use:infiniteHistory class="flex min-h-12 items-center justify-center gap-2 rounded-lg px-3 py-3 text-[10.5px] text-muted-foreground">
          {#if historyLoadingMore}
            <Spinner size="sm" color="default" />
            加载更多记录…
          {:else if historyHasMore}
            继续滚动加载更多
          {:else if nativeExport}
            已加载当前筛选下保留的 {historyView.length} 条记录
          {/if}
        </div>
{/snippet}

{#snippet emptyConnections()}
  <div class="flex flex-1 flex-col items-center justify-center gap-1.5 px-6 py-8 text-center">
    {#if currentSource.length === 0 && (activeTab === 'live' || !historySummary?.retainedRecords)}
      <strong class="text-xs font-semibold text-foreground">{activeTab === 'live' ? '暂无活动连接' : '暂无连接记录'}</strong>
      {#if nativeExport}
        <span class="text-[11px] text-muted-foreground">{activeTab === 'live' ? '活动连接建立后会自动显示' : '完成的连接会自动显示并保存在本地'}</span>
      {/if}
    {:else}
      <strong class="text-xs font-semibold text-foreground">无匹配结果</strong>
      <span class="text-[11px] text-muted-foreground">调整搜索关键词或筛选条件</span>
    {/if}
  </div>
{/snippet}

<svelte:window onclick={() => actionsOpen = false} onkeydown={handleWindowKeydown} />

<Tabs.Root bind:value={activeTab} class={`connections-shell desk-card ${nativeExport ? 'mobile-connections' : ''} flex min-h-0 flex-1 flex-col gap-0 overflow-hidden animate-fade-in`}>
  {#if nativeExport}
  <header class="grid grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-3 border-b border-border px-3.5 py-2.5">
    <div class="flex min-w-0 items-center gap-2">
      <span class="text-[13px] font-semibold text-foreground">连接</span>
      <Badge
        variant="secondary"
        class="h-5 min-w-6 rounded-md px-1.5 font-mono text-[10px]"
        title={activeTab === 'history' ? '已加载记录数' : activeTab === 'devices' ? '在线设备数' : '当前活动连接数'}
      >
        {activeTab === 'live' ? liveSource.length : activeTab === 'devices' ? lanDevices.length : historyView.length}
      </Badge>
    </div>

    <Tabs.List class="h-8 justify-self-center" aria-label="连接数据范围">
      <Tabs.Trigger class="min-w-[72px] text-xs" value="live">实时连接</Tabs.Trigger>
      <Tabs.Trigger class="min-w-[64px] text-xs" value="devices">设备</Tabs.Trigger>
      <Tabs.Trigger class="min-w-[72px] text-xs" value="history">连接记录</Tabs.Trigger>
    </Tabs.List>

    <div
      class={`flex items-center justify-self-end gap-1.5 text-[10.5px] ${eventStatusClass()}`}
      title={coreEvents.lastError ?? eventStatusLabel()}
      aria-label={eventStatusLabel()}
    >
      <span class="size-1.5 rounded-full bg-current opacity-75"></span>
      <span class="hidden sm:inline">{eventStatusLabel()}</span>
    </div>
  </header>
  {/if}
  <div class={nativeExport ? 'flex flex-wrap items-center gap-2 border-b border-border px-3 py-2' : 'connection-toolbar'}>
    {#if !nativeExport}
    <Tabs.List class="h-8 justify-self-center" aria-label="连接数据范围">
      <Tabs.Trigger class="min-w-[72px] text-xs" value="live">实时连接</Tabs.Trigger>
      <Tabs.Trigger class="min-w-[58px] text-xs" value="devices">设备</Tabs.Trigger>
      <Tabs.Trigger class="min-w-[72px] text-xs" value="history">连接记录</Tabs.Trigger>
    </Tabs.List>
    {/if}

    <div class={nativeExport ? 'relative min-w-[220px] max-w-md flex-1' : 'connection-search relative'}>
      <Search class="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
      <Input
        type="search"
        class="h-[30px] pl-8 pr-7 text-xs"
        aria-label="搜索连接"
        placeholder={nativeExport ? '搜索目标、进程、出口、规则或 ID' : '搜索目标、进程或规则'}
        bind:value={searchQuery}
        onkeydown={(event) => { if (event.key === 'Escape' && searchQuery) { event.stopPropagation(); searchQuery = ''; } }}
      />
      {#if searchQuery}
        <button
          data-slot="surface-button"
          type="button"
          class="absolute right-1.5 top-1/2 -translate-y-1/2 inline-flex size-4.5 items-center justify-center rounded-full text-muted-foreground hover:bg-muted hover:text-foreground text-xs leading-none cursor-pointer"
          aria-label="清除搜索"
          title="清除搜索"
          onclick={() => (searchQuery = '')}
        >
          ×
        </button>
      {/if}
    </div>

    {#if nativeExport}
    <Button
      variant="outline"
      size="sm"
      aria-pressed={filtersOpen}
      onclick={() => filtersOpen = !filtersOpen}
    >
      <SlidersHorizontal data-icon="inline-start" class="size-3.5" />
      筛选
      {#if structuredFilterCount > 0}
        <span class="ml-0.5 inline-flex min-w-4 items-center justify-center rounded-full bg-primary px-1 text-[9px] leading-4 text-primary-foreground">
          {structuredFilterCount}
        </span>
      {/if}
    </Button>

    {:else}
      <Popover.Root bind:open={filtersOpen}>
        <Popover.Trigger>
          {#snippet child({props})}
            <Button {...props} size="icon" variant={structuredFilterCount ? 'secondary' : 'ghost'}
              aria-label="筛选" title={structuredFilterCount ? `筛选（${structuredFilterCount} 项）` : '筛选'}
              aria-describedby={structuredFilterCount ? `${instanceId}-filter-count` : undefined}>
              <SlidersHorizontal />
              {#if structuredFilterCount}<span class="sr-only" id={`${instanceId}-filter-count`}>已应用 {structuredFilterCount} 项</span>{/if}
            </Button>
          {/snippet}
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content class="z-[var(--layer-menu)] w-[min(430px,calc(100vw_-_24px))] rounded-lg border border-border bg-popover p-3 text-popover-foreground shadow-lg" align="start" sideOffset={6} aria-label="连接筛选">
            <div class="filter-options">{@render filterFields()}</div>
            {#if activeTab === 'history'}
              <div class="filter-times">{@render timeFields()}</div>
            {/if}
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    {/if}

    <div class="ml-auto flex shrink-0 items-center gap-1">
      {#if activeTab === 'live' && !nativeExport}
        <Segmented.Root aria-label="流量显示方式" bind:value={metricMode}>
          <Segmented.Item value="rate">速率</Segmented.Item>
          <Segmented.Item value="total">累计</Segmented.Item>
        </Segmented.Root>
      {/if}
      {#if nativeExport}
      <Button
        variant={(activeTab === 'live' ? livePaused : historyPaused) ? 'secondary' : 'outline'}
        size="sm"
        aria-pressed={activeTab === 'live' ? livePaused : historyPaused}
        onclick={activeTab === 'live' ? toggleLivePause : toggleHistoryPause}
      >
        {#if activeTab === 'live' ? livePaused : historyPaused}
          <Play data-icon="inline-start" class="size-3.5" />继续查看
        {:else}
          <Pause data-icon="inline-start" class="size-3.5" />暂停查看
        {/if}
      </Button>

      {:else}
        <Button size="icon" variant={paused ? 'secondary' : 'ghost'} title={paused ? '继续查看' : '暂停查看'}
          aria-label={paused ? '继续查看' : '暂停查看'} aria-pressed={paused}
          onclick={activeTab === 'live' ? toggleLivePause : toggleHistoryPause}>
          {#if paused}<Play />{:else}<Pause />{/if}
        </Button>
        {#if activeTab === 'history'}
          <Dialog.Root>
            <Dialog.Trigger>
              {#snippet child({ props })}
                <Button {...props} variant="ghost" size="icon" title="记录范围与保留限制" aria-label="记录范围与保留限制"
                  class={historySummary?.writeFailuresSinceClientStart ? 'text-destructive' : ''}><Info /></Button>
              {/snippet}
            </Dialog.Trigger>
            <Dialog.Content>
              <Dialog.Header><Dialog.Title>记录范围与保留限制</Dialog.Title></Dialog.Header>
              <Dialog.Body><ConnectionHistoryCoverage summary={historySummary} expanded /></Dialog.Body>
            </Dialog.Content>
          </Dialog.Root>
          <Button variant="ghost" size="icon" title="导出筛选记录" aria-label="导出筛选记录" aria-busy={exporting}
            aria-describedby={`${instanceId}-export-summary`}
            disabled={exporting || historyLoading || Boolean(historyError)} onclick={exportHistory}>
            {#if exporting}<Spinner size="sm" />{:else}<Download />{/if}
            <span class="sr-only" id={`${instanceId}-export-summary`}>导出全部符合筛选的本地记录，包含地址、进程和路由信息。</span>
          </Button>
        {/if}
      {/if}

      <div class="relative">
        <Button
          variant="ghost"
          size="icon-sm"
          title="更多操作"
          aria-label="更多操作"
          aria-haspopup="menu"
          aria-expanded={actionsOpen}
          onclick={(event) => {
            event.stopPropagation();
            actionsOpen = !actionsOpen;
          }}
        >
          <MoreHorizontal class="size-4" />
        </Button>

        {#if actionsOpen}
          <div
            class="absolute right-0 top-[calc(100%+6px)] z-50 w-52 rounded-lg border border-border bg-popover p-1 shadow-lg"
            role="menu"
            aria-label="连接操作"
          >
            {#if activeTab === 'live'}
              <Button
                variant="ghost"
                size="sm"
                class="w-full justify-start text-destructive hover:text-destructive"
                role="menuitem"
                disabled={!canCloseConnections}
                title={canCloseConnections ? '读取宿主实际连接并明确选择，不继承当前展示对象' : closeUnavailableReason}
                onclick={() => {
                  actionsOpen = false;
                  closeWorkspace?.begin('list');
                }}
              >
                <CircleX data-icon="inline-start" class="size-3.5" />
                选择连接关闭
              </Button>
            {:else}
              {#if !nativeExport && exportPath}
                <Button variant="ghost" size="sm" role="menuitem" class="w-full justify-start" onclick={revealExport}>
                  <FolderOpen data-icon="inline-start" class="size-3.5" />打开导出位置
                </Button>
              {/if}
              <Button
                variant="ghost"
                size="sm"
                class="w-full justify-start text-destructive hover:text-destructive"
                role="menuitem"
                disabled={clearingHistory}
                onclick={() => {
                  actionsOpen = false;
                  clearHistoryConfirm = true;
                }}
              >
                <Trash2 data-icon="inline-start" class="size-3.5" />
                清空连接记录
              </Button>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  </div>

  {#if activeTab === 'history' && nativeExport}
    <ConnectionHistoryCoverage summary={historySummary} />
    <div class="flex flex-wrap items-end gap-2 border-b border-border px-3 py-2">
      {@render timeFields()}
      {#if capturedAfter || capturedBefore}
        <Button variant="ghost" size="sm" onclick={() => { capturedAfter = ''; capturedBefore = ''; }}>清除时间</Button>
      {/if}
      <Button variant="outline" size="sm" disabled={exporting || historyLoading || Boolean(historyError)} onclick={exportHistory}>
        {exporting ? '导出中…' : '导出筛选记录'}
      </Button>
      <span class="basis-full text-[10px] text-muted-foreground">预览固定筛选的本地完成连接；最多2000条、2MiB。地址及域名会明确提醒，自由文本与凭据排除。</span>
    </div>
  {/if}

  <FlowCloseWorkspace bind:this={closeWorkspace}/>

  {#if activeTab === 'live'}

    {#if nativeExport}
    <p class="border-b border-border px-3 py-1 text-[10px] text-muted-foreground">实时视图最多保留 500 条、每次展示前 200 条；不是所有连接的完整存档。</p>
    <div class="flex flex-wrap items-center gap-2 border-b border-border px-3 py-2"><Button variant="outline" size="sm" onclick={exportActive}>导出筛选活动连接</Button><span class="text-[10px] text-muted-foreground">按当前搜索、协议与出口读取真实内核快照；暂停展示不代替内核查询。固定后最多2000条、2MiB。</span></div>{/if}
  {/if}

  {#if activeTab === 'live' && !canCloseConnections}
    <div class="border-b border-border bg-amber-500/5 px-3 py-2 text-[10.5px] text-amber-700 dark:text-amber-400" role="status">
      {closeUnavailableReason}
    </div>
  {/if}

  {#if nativeExport && filtersOpen}
    <div class="flex flex-wrap items-center gap-2 border-b border-border bg-muted/20 px-3 py-2">
      {@render filterFields()}
    </div>
  {/if}

  {#if livePaused && activeTab === 'live'}
    <div class="flex items-center gap-2 border-b border-border bg-muted/30 px-3 py-2 text-[10.5px] text-muted-foreground" role="status">
      <Pause class="size-3.5" />
      <span>列表显示已暂停，后台实时连接状态仍在更新。</span>
      <Badge variant="outline" class="ml-auto h-5 rounded-md px-1.5 text-[9.5px]">
        {pendingLiveChanges > 0 ? `${pendingLiveChanges} 个连接发生变化` : '暂无连接变化'}
      </Badge>
    </div>
  {:else if historyPaused && activeTab === 'history'}
    <div class="flex items-center gap-2 border-b border-border bg-muted/30 px-3 py-2 text-[10.5px] text-muted-foreground" role="status">
      <Pause class="size-3.5" />
      <span>连接记录自动更新已暂停，当前列表仍可继续浏览和筛选。</span>
      <Badge variant="outline" class="ml-auto h-5 rounded-md px-1.5 text-[9.5px]">
        {historyPendingEvents > 0 ? `${historyPendingEvents} 条新记录` : '暂无新记录'}
      </Badge>
    </div>
  {/if}

  {#if historyError && activeTab === 'history'}
    <div class="flex items-center gap-3 border-b border-border bg-destructive/5 px-3 py-2 text-xs text-destructive">
      <span class="min-w-0 flex-1 truncate">{historyError}</span>
      <Button variant="ghost" size="xs" class="text-destructive hover:text-destructive" onclick={refreshHistory}>
        重试
      </Button>
    </div>
  {/if}

  {#if activeTab === 'devices'}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (The labeled scrolling region must accept keyboard scrolling.) -->
    <div class="connection-scroll" role="region" aria-label="在线设备列表" tabindex="0">
      {#if filteredLanDevices.length > 0}
        <table class="activity-table">
          <caption class="sr-only">在线设备</caption>
          <thead><tr>
            <th scope="col">设备（MAC / IP）</th>
            <th class="transport" scope="col">连接</th>
            <th class="traffic" scope="col">↑ 上传</th>
            <th class="traffic" scope="col">↓ 下载</th>
            <th class="action" scope="col"><span class="sr-only">分流操作</span></th>
          </tr></thead>
          <tbody>
            {#each filteredLanDevices as device (device.key)}
              <tr>
                <td>
                  <button
                    data-slot="surface-button"
                    type="button"
                    class="flex flex-col text-left bg-transparent border-0 p-0 cursor-pointer"
                    onclick={() => {
                      searchQuery = device.mac ?? device.ips[0] ?? '';
                      activeTab = 'live';
                    }}
                  >
                    <span class="font-mono text-xs font-medium text-foreground">{device.mac ?? device.ips[0]}</span>
                    {#if device.mac && device.ips.length > 0}
                      <span class="font-mono text-[10.5px] text-muted-foreground">{device.ips.join(', ')}</span>
                    {/if}
                  </button>
                </td>
                <td class="subtle font-mono">{device.activeCount}</td>
                <td class="traffic">{metricMode === 'total' ? formatBytes(device.bytesUp) : `${formatBytes(device.throughputUpBps)}/s`}</td>
                <td class="traffic">{metricMode === 'total' ? formatBytes(device.bytesDown) : `${formatBytes(device.throughputDownBps)}/s`}</td>
                <td class="connection-action">
                  {#if device.mac}
                    <Button
                      variant="ghost"
                      size="xs"
                      onclick={() => store.openRouteRulePrefill({ conditionKind: 'source_mac', valuesText: device.mac! })}
                    >
                      按 MAC 分流
                    </Button>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {:else}
        <div class="flex flex-1 flex-col items-center justify-center gap-1.5 px-6 py-8 text-center">
          <strong class="text-xs font-semibold text-foreground">{lanDevices.length === 0 ? '暂无在线设备' : '无匹配设备'}</strong>
        </div>
      {/if}
    </div>
  {:else if activeTab === 'history' && historyLoading}
    <div class="flex flex-1 items-center justify-center gap-2 text-xs text-muted-foreground">
      <Spinner size="sm" color="default" />
      加载连接记录…
    </div>
  {:else if !nativeExport}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (The labeled scrolling region must accept keyboard scrolling.) -->
    <div bind:this={historyScrollElement} class="connection-scroll" role="region" aria-label="连接列表" tabindex="0">
      <table class="activity-table">
        <caption class="sr-only">{activeTab === 'live' ? '实时连接' : '连接记录'}</caption>
        <thead><tr>
          <th scope="col">目标地址</th>
          <th class="transport" scope="col">协议</th>
          <th class="route" scope="col">出口</th>
          <th class="traffic" scope="col">↑ 上传</th>
          <th class="traffic" scope="col">↓ 下载</th>
          <th class="timing" scope="col">时长</th>
          <th class="rule" scope="col">规则</th>
          {#if activeTab === 'live'}
            <th class="action" scope="col"><span class="sr-only">连接操作</span></th>
          {:else}
            <th class="capture-time" scope="col">记录时间</th>
          {/if}
        </tr></thead>
        <tbody>
          {#each visibleConnections as connection (connectionKey(connection))}
            <tr>
              <td><Button variant="ghost" class="connection-target" aria-label={`查看连接 ${connection.destination}`} title={connection.destination}
                onclick={() => openDetails(connection)}>{connection.destination}</Button></td>
              <td class="subtle">{connection.protocol.toUpperCase()}</td>
              <td title={connection.outboundTag}>{connection.outboundTag ?? '—'}</td>
              <td class="traffic">{(activeTab === 'history' || metricMode === 'total') ? formatBytes(connection.bytesUp) : isNumber(connection.throughputUpBps) ? formatBytes(connection.throughputUpBps) + '/s' : '—'}</td>
              <td class="traffic">{(activeTab === 'history' || metricMode === 'total') ? formatBytes(connection.bytesDown) : isNumber(connection.throughputDownBps) ? formatBytes(connection.throughputDownBps) + '/s' : '—'}</td>
              <td class="subtle duration" title={formatTimestamp(connection) + ' · #' + connection.flowId}>{formatDuration(connection)}</td>
              <td class="rule subtle" title={connection.matchedRule}>{connection.matchedRule ?? '—'}</td>
              {#if activeTab === 'live'}
              <td class="connection-action"><Button variant="ghost" size="icon-sm" class="hover:text-destructive"
                  disabled={!canCloseConnections} title={canCloseConnections ? '打开连接核对选择器，原行不会自动选中' : closeUnavailableReason}
                  aria-label={`核对终止连接 ${connection.destination}`} onclick={() => requestSingleTerminate(connection)}>
                  <CircleX class="size-3.5" />
                </Button></td>
              {:else}
                <td class="subtle captured" title={connection.outcome ?? connection.closeReason}>{formatTimestamp(connection, connection.capturedAtUnixMs)}</td>
              {/if}
            </tr>
          {/each}
        </tbody>
      </table>
      {#if !visibleConnections.length}
        {@render emptyConnections()}
      {:else if activeTab === 'history' && (historyHasMore || historyLoadingMore)}
        {@render historyTail()}
      {:else if filteredConnections.length > visibleConnections.length}
        <p class="py-2 text-center text-xs text-muted-foreground">仅渲染前 {visibleConnections.length} / {filteredConnections.length} 条，请使用筛选缩小范围</p>
      {/if}
    </div>
  {:else if !visibleConnections.length}
    {@render emptyConnections()}
  {:else}
    <div bind:this={historyScrollElement} class="min-h-0 flex-1 space-y-1 overflow-y-auto p-1.5">
      {#each visibleConnections as connection (connectionKey(connection))}
        <article
          class="group relative flex rounded-lg border border-border/70 bg-background transition-colors hover:bg-muted/40"
          style="content-visibility: auto; contain-intrinsic-size: 82px;"
        >
          <button data-slot="surface-button"
            type="button"
            class="flex min-w-0 flex-1 flex-col gap-2 bg-transparent px-3.5 py-3 pr-20 text-left text-foreground outline-none focus-visible:bg-muted/50"
            aria-label={`查看连接 ${connection.destination}`}
            onclick={() => openDetails(connection)}
          >
            <div class="flex min-w-0 items-center justify-between gap-3">
              <div class="flex min-w-0 items-center gap-1.5 overflow-hidden">
                <span class="truncate font-mono text-xs font-semibold" title={connection.destination}>{connection.destination}</span>
                <Badge variant="secondary" class="h-[18px] rounded px-1.5 text-[9px] font-semibold">
                  {connection.protocol.toUpperCase()}
                </Badge>
                {#if connection.policyTag}
                  <Badge variant="outline" class="h-[18px] max-w-32 truncate rounded px-1.5 text-[9px]">
                    {connection.policyTag}
                  </Badge>
                {/if}
                {#if connection.outcome}
                  <Badge variant="outline" class="h-[18px] rounded px-1.5 text-[9px]">
                    {connection.outcome}
                  </Badge>
                {/if}
              </div>
              <span class="shrink-0 font-mono text-[10px] text-muted-foreground">{formatTimestamp(connection)}</span>
            </div>

            <div class="flex min-w-0 items-center gap-1.5 font-mono text-[10.5px] text-muted-foreground">
              <span class="truncate">{sourceLabel(connection)}</span>
              {#if connection.outboundTag}
                <span class="opacity-50">→</span>
                <span class="truncate font-semibold text-foreground">{connection.outboundTag}</span>
              {/if}
              <span class="ml-auto shrink-0 opacity-55">#{connection.flowId}</span>
            </div>

            <div class="flex items-center gap-3 font-mono text-[10.5px] text-muted-foreground">
              <span>↑ {listMetric(connection, 'up')}</span>
              <span>↓ {listMetric(connection, 'down')}</span>
              <span>{formatDuration(connection)}</span>
            </div>
          </button>

          {#if connection.origin === 'active'}
            <Button
              variant="outline"
              size="xs"
              class="absolute right-2 top-1/2 h-7 -translate-y-1/2 gap-1 px-2 text-[10px] text-muted-foreground opacity-75 transition-colors hover:border-destructive/40 hover:text-destructive focus-visible:opacity-100 disabled:opacity-45"
              disabled={!canCloseConnections}
              title={canCloseConnections ? '打开真实连接核对选择器，原行不会自动选中' : closeUnavailableReason}
              aria-label={`终止连接 ${connection.destination}`}
              onclick={() => requestSingleTerminate(connection)}
            >
              <CircleX class="size-3.5" />
              终止
            </Button>
          {/if}
        </article>
      {/each}

      {#if activeTab === 'live' && filteredConnections.length > visibleConnections.length}
        <div class="px-3 py-2 text-center text-[10.5px] text-muted-foreground">
          仅渲染前 {visibleConnections.length} / {filteredConnections.length} 条，请使用筛选缩小范围
        </div>
      {:else if activeTab === 'history'}
        {@render historyTail()}
      {/if}
    </div>
  {/if}

  {#if !nativeExport}
  <footer class="flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-border px-3.5 py-2 text-xs text-muted-foreground">
    <span class={eventStatusClass()}>{eventStatusLabel()}</span>
    {#if activeTab === 'live'}
      <span>已采样 {liveSource.length} 条 · 最多保留 500 条</span>
      <span class="ml-auto">显示 {visibleConnections.length} 条 · 上限 200 条</span>
    {:else}
      <span>已加载 {historyView.length} 条记录</span>
      {#if historySummary}<span class="ml-auto">本地 {historySummary.retainedRecords} 条 · 匹配 {historySummary.matchedRecords} 条</span>{/if}
    {/if}
  </footer>
  {/if}

  <ConnectionDetailsDrawer
    desktopLive={!nativeExport && selectedConnection?.origin === 'active'}
    connection={selectedConnection}
    canTerminate={selectedConnection?.origin === 'active' && canCloseConnections}
    terminateUnavailableReason={closeUnavailableReason}
    terminating={false}
    onclose={() => selectedKey = null}
    onrequestterminate={requestSingleTerminate}
  />
</Tabs.Root>

<ActionConfirmDialog
  open={clearHistoryConfirm}
  title="清空本地连接记录？"
  description="只删除客户端保存的连接历史，不会关闭活动连接，也不会清空其他诊断日志。"
  confirmLabel="清空记录"
  busyLabel="清空中…"
  busy={clearingHistory}
  destructive
  onClose={() => clearHistoryConfirm = false}
  onConfirm={clearHistory}
/>

<ConnectionExportDialog bind:open={nativeExportOpen} query={nativeExportQuery} source={nativeExportSource}/>

<style>
  :global(.mobile-connections) :global(button) {min-height:44px;}

  :global(.connections-shell) {
    position: relative;
  }

  .connection-toolbar { display:flex; flex:none; flex-wrap:wrap; align-items:center; gap:6px; padding:10px 14px; border-bottom:1px solid var(--border); }
  .connection-search { min-width:110px; flex:1 1 180px; }
  .filter-options,.filter-times { display:flex; flex-wrap:wrap; align-items:center; gap:8px; }
  .filter-times { margin-top:10px; }
  .filter-times label { flex:1 1 160px; }
  .connection-scroll { display:flex; flex:1; flex-direction:column; min-height:0; overflow:auto; overscroll-behavior:contain; container-type:inline-size; }
  .activity-table { width:100%; table-layout:fixed; border-spacing:0; text-align:left; font-size:12px; line-height:18px; font-variant-numeric:tabular-nums; }
  .activity-table thead { position:sticky; top:0; z-index:1; background:var(--card); color:var(--muted-foreground); }
  .activity-table th { font-size:11px; font-weight:500; padding:7px 8px; border-bottom:1px solid var(--border); white-space:nowrap; }
  .activity-table td { padding:1px 8px; border-bottom:1px solid color-mix(in srgb,var(--border) 48%,transparent); overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .activity-table th:first-child,.activity-table td:first-child { padding-left:14px; }
  .activity-table tbody tr { height:32px; }
  .activity-table tr:is(:hover,:focus-within) td { background:var(--muted); }
  .activity-table .transport { width:58px; }
  .activity-table .rule { width:15%; }
  .activity-table .route { width:19%; }
  .activity-table th.traffic { width:79px; }
  .activity-table .traffic { text-align:right; }
  .activity-table .timing { width:70px; }
  .activity-table .action { width:44px; }
  .activity-table .connection-action { padding-inline:4px 8px; text-align:center; text-overflow:clip; }
  .activity-table .capture-time { width:108px; }
  .activity-table .subtle { font-size:11px; color:var(--muted-foreground); }
  :global(.activity-table .connection-target) { display:block; width:100%; height:auto; padding:2px 0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; text-align:left; color:var(--foreground); font:inherit; font-weight:550; }
  @container (max-width:700px) {
    .activity-table .rule { display:none; }
  }
  @container (max-width:500px) {
    .activity-table .timing,.activity-table .duration,.activity-table .capture-time,.activity-table .captured { display:none; }
    .activity-table th.traffic { width:55px; }
  }
</style>
