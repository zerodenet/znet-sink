<script lang="ts">
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { onMount, untrack, tick } from 'svelte';
  import {
    Check,
    ChevronDown,
    CircleAlert,
    Copy,
    Download,
    Pause,
    Play,
    RefreshCw,
    Search,
    Shield,
    Trash2,
    WrapText,
    X,
  } from '@lucide/svelte';
  import { getAppErrorMessage, getLogs, clearLogs } from '$lib/services/core';
  import { coreEvents } from '$lib/services/core-events.svelte';
  import { previewLogExport, deliverLogExport, discardLogExport } from '$lib/services/log-export';
  import { copyRawLogs, saveRawLogs } from '$lib/services/log-raw';
  import { fixedLogSelection, type LogExportPreview, type RawLogReceipt } from '$lib/types/log-export';
  import {getNativeDocumentCapabilities,documentReceiptMessage} from '$lib/services/native-documents';
  import * as Dialog from '$lib/components/ui/dialog';
  import { createLatestRequestGate } from '$lib/services/latest-request-gate.js';
  import { logWindow } from '$lib/services/log-window';
  import { mergeLogPage } from '$lib/services/log-page';
  import { logHeadline, logContext, rawLogMessage as displayMessage } from '$lib/services/log-presentation';
  import type { LogEntry, LogLevel, LogPage, LogQuery, LogSource } from '$lib/types/logs';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';

  const PAGE_SIZE = 400;

  type FeedbackTone = 'success' | 'error';
  interface CopyFeedback {
    tone: FeedbackTone;
    message: string;
  }

  let logs = $state.raw<LogEntry[]>([]);
  let loading = $state(true);
  let refreshing = $state(false);
  let loadingMore = $state(false);
  let clearing = $state(false);
  let liveUpdates = $state(true);
  let followLatest = $state(true);
  let wrapMessages = $state(true);
  let hasMore = $state(false);
  let selectedSource = $state<LogSource | 'all'>('all');
  let selectedLevel = $state<LogLevel | 'all'>('all');
  let searchQuery = $state('');
  let expandedLogId = $state<number | null>(null);
  let unseenCount = $state(0);
  let pendingSignals = $state(0);
  let loadError = $state('');
  let copyFeedback = $state<CopyFeedback | null>(null);
  let clearArmed = $state(false);
  let exportOpen = $state(false);
  let exportBusy = $state(false);
  let exportPreview = $state<LogExportPreview|null>(null);
  let nativeDelivery = $state(false);
  let exportMessage = $state<string|null>(null);
  let exportGeneration = 0;
  let exportRangeLabel = $state('');
  let platform = $state<'desktop' | 'mobile' | null>(null);
  const desktopMode = $derived(platform !== 'mobile');
  let copyBusy = $state(false);
  let rawSaveOpen = $state(false);
  let rawSaveBusy = $state(false);
  let rawSaveMessage = $state<string | null>(null);

  let viewportTop = $state(0);
  let viewportHeight = $state(500);
  let viewportWidth = $state(0);
  const searchTexts = new WeakMap<LogEntry, string>();
  let rowHeights = $state.raw(new Map<number, number>());
  let disposed = false;
  let signalTimer: ReturnType<typeof setTimeout> | null = null;
  let rowObserver: ResizeObserver | null = null;
  const rowIds = new Map<Element, number>();
  const pendingMeasurements = new Map<number, number>();
  let measurementFrame = 0;
  let queryGeneration = 0;
  let backgroundRefreshInFlight = false;
  const refreshGate = createLatestRequestGate();
  let lastLogTick = -1;
  let shouldScrollToLatest = false;
  let feedbackTimer: ReturnType<typeof setTimeout> | null = null;
  let clearArmTimer: ReturnType<typeof setTimeout> | null = null;
  let logBodyEl: HTMLDivElement | undefined = $state();
  // Input.ref has a null fallback. Svelte 5 rejects binding an undefined
  // parent value to a bindable prop with a non-undefined fallback before the
  // element mounts, which previously crashed the production logs tab.
  let searchEl: HTMLInputElement | null = $state(null);

  const sources: Array<{ value: LogSource | 'all'; label: string }> = [
    { value: 'all', label: '全部' },
    { value: 'app', label: '应用' },
    { value: 'core', label: '内核' },
    { value: 'plugin', label: '插件' },
  ];

  const levels: Array<{ value: LogLevel | 'all'; label: string; title: string }> = [
    { value: 'all', label: '全部', title: '显示全部级别' },
    { value: 'error', label: '错误', title: '仅显示错误' },
    { value: 'warn', label: '警告', title: '仅显示警告' },
    { value: 'info', label: '信息', title: '仅显示信息' },
    { value: 'debug', label: '调试', title: '仅显示调试' },
    { value: 'trace', label: '跟踪', title: '仅显示跟踪' },
  ];

  const orderedLogs = $derived([...logs].reverse());
  const normalizedSearch = $derived(searchQuery.trim().toLocaleLowerCase());
  const visibleLogs = $derived.by(() => {
    if (!normalizedSearch) return orderedLogs;
    return orderedLogs.filter((log) => logSearchText(log).includes(normalizedSearch));
  });
  const windowed = $derived(logWindow(visibleLogs.map(log => log.id), rowHeights, viewportTop, viewportHeight));
  const renderedLogs = $derived(visibleLogs.slice(windowed.start, windowed.end));
  const errorCount = $derived(logs.filter((log) => log.level === 'error').length);
  const warningCount = $derived(logs.filter((log) => log.level === 'warn').length);
  const rawSaveScopeLabel = $derived(
    `保存范围：来源 ${selectedSource === 'all' ? '全部' : selectedSource} · 级别 ${selectedLevel === 'all' ? '全部' : selectedLevel} · ${searchQuery.trim() ? '已应用搜索（不导出搜索词）' : '未搜索'} · 当前可见 ${visibleLogs.length} 条${hasMore ? '（还有更早日志未加载）' : ''}`,
  );

  function buildQuery(beforeId?: number): LogQuery {
    return {
      source: selectedSource === 'all' ? undefined : selectedSource,
      level: selectedLevel === 'all' ? undefined : selectedLevel,
      limit: PAGE_SIZE,
      beforeId,
    };
  }

  function syncHasMore(page: LogPage, items: LogEntry[]) {
    if (page.oldestAvailableId == null || items.length === 0) {
      hasMore = false;
      return;
    }
    hasMore = page.hasMore || items[0].id > page.oldestAvailableId;
  }

  function captureScrollAnchor() {
    if (followLatest || !logBodyEl) return null;
    // Anchor the row being read, not a preceding overscan row whose measured
    // height can change independently of the visible content.
    const top = logBodyEl.scrollTop;
    let index = windowed.start;
    while (index < visibleLogs.length && windowed.offsets[index + 1] <= top) index++;
    return visibleLogs[index]
      ? { id: visibleLogs[index].id, offset: top - windowed.offsets[index] } : null;
  }

  async function refreshLogs(options: {
    replace?: boolean;
    generation?: number;
    forceFollow?: boolean;
  } = {}) {
    const generation = options.generation ?? queryGeneration;
    const request = refreshGate.begin(generation);
    const knownIds = new Set(logs.map((entry) => entry.id));
    refreshing = true;
    try {
      const page = await getLogs(buildQuery());
      if (!refreshGate.canApply(request)) return;

      const nextLogs =
        options.replace || (page.items.length === 0 && page.oldestAvailableId == null)
          ? mergeLogPage([], page)
          : mergeLogPage(logs, page);
      const addedCount = nextLogs.reduce(
        (count, entry) => count + (knownIds.has(entry.id) ? 0 : 1),
        0,
      );
      const anchor = captureScrollAnchor();
      logs = nextLogs;
      if (anchor) void tick().then(() => {
        if (disposed || !logBodyEl || followLatest) return;
        const index = visibleLogs.findIndex(log => log.id === anchor.id);
        if (index >= 0) {
          logBodyEl.scrollTop = windowed.offsets[index] + anchor.offset;
          viewportTop = logBodyEl.scrollTop;
        }
      });
      syncHasMore(page, logs);
      loadError = '';

      if (options.forceFollow || (followLatest && addedCount > 0)) {
        shouldScrollToLatest = true;
      } else if (!followLatest && addedCount > 0) {
        unseenCount += addedCount;
      }
    } catch (cause) {
      if (refreshGate.canApply(request)) {
        loadError = getAppErrorMessage(cause, '读取日志失败');
      }
    } finally {
      if (refreshGate.isLatest(request)) {
        loading = false;
        refreshing = false;
      }
    }
  }

  async function refreshLogsInBackground() {
    if (disposed || document.visibilityState === 'hidden' || backgroundRefreshInFlight || loading || refreshing || loadingMore || clearing) return;
    backgroundRefreshInFlight = true;
    try {
      await refreshLogs();
    } finally {
      backgroundRefreshInFlight = false;
    }
  }

  async function loadMoreLogs() {
    if (loadingMore || logs.length === 0) return;

    const generation = queryGeneration;
    loadingMore = true;
    try {
      const page = await getLogs(buildQuery(logs[0].id));
      if (!refreshGate.isCurrentGeneration(generation)) return;
      logs = mergeLogPage(logs, page);
      syncHasMore(page, logs);
      loadError = '';
    } catch (cause) {
      if (refreshGate.isCurrentGeneration(generation)) {
        loadError = getAppErrorMessage(cause, '加载更多日志失败');
      }
    } finally {
      if (refreshGate.isCurrentGeneration(generation)) loadingMore = false;
    }
  }

  function armClear() {
    if (clearing) return;
    if (clearArmed) {
      void handleClear();
      return;
    }

    clearArmed = true;
    if (clearArmTimer) clearTimeout(clearArmTimer);
    clearArmTimer = setTimeout(() => {
      clearArmed = false;
      clearArmTimer = null;
    }, 4_000);
  }

  async function handleClear() {
    clearArmed = false;
    if (clearArmTimer) clearTimeout(clearArmTimer);
    clearArmTimer = null;
    clearing = true;
    queryGeneration = refreshGate.reset();
    loading = false;
    refreshing = false;
    loadingMore = false;
    try {
      await clearLogs();
      logs = [];
      hasMore = false;
      unseenCount = 0;
      expandedLogId = null;
      loadError = '';
      showFeedback('success', '日志已清空');
    } catch (cause) {
      loadError = getAppErrorMessage(cause, '清空日志失败');
      showFeedback('error', loadError);
    } finally {
      clearing = false;
    }
  }

  async function copyLastError() {
    const errors = logs.filter((log) => log.level === 'error');
    if (errors.length === 0) return;
    const latest = errors[errors.length - 1];
    if (desktopMode) {
      await copyRawLogsSelection(
        [latest],
        false,
        () => `已复制最近错误 #${latest.id}（原始正文与字段）`,
      );
    } else {
      await copyLog(latest);
    }
  }

  function pad(value: number, width = 2): string {
    return String(value).padStart(width, '0');
  }

  function formatTime(ms: number): string {
    const date = new Date(ms);
    return `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}.${pad(date.getMilliseconds(), 3)}`;
  }

  function formatFullTime(ms: number): string {
    return `${new Date(ms).toLocaleString('zh-CN', { hour12: false })}.${pad(new Date(ms).getMilliseconds(), 3)}`;
  }

  function formattedFields(log: LogEntry): string {
    if (log.fields == null) return '无结构化字段';
    try {
      return JSON.stringify(log.fields, null, 2);
    } catch {
      return String(log.fields);
    }
  }

  function logSearchText(log: LogEntry): string {
    const cached = searchTexts.get(log);
    if (cached !== undefined) return cached;
    const text = [
      String(log.id),
      log.source,
      log.level,
      log.message,
      displayMessage(log),
      logHeadline(log),
      logContext(log).join(' '),
      formattedFields(log),
    ].join('\n').toLocaleLowerCase();
    searchTexts.set(log, text);
    return text;
  }

  function levelLabel(level: LogLevel): string {
    return ({ trace: '跟踪', debug: '调试', info: '信息', warn: '警告', error: '错误' })[level];
  }

  function showFeedback(tone: FeedbackTone, message: string) {
    if (disposed) return;
    copyFeedback = { tone, message };
    if (feedbackTimer) clearTimeout(feedbackTimer);
    feedbackTimer = setTimeout(() => {
      copyFeedback = null;
      feedbackTimer = null;
    }, tone === 'success' ? 2_200 : 5_000);
  }

  async function prepareExport(selected:LogEntry[]) {
    if(exportBusy)return;
    const generation=++exportGeneration;
    exportRangeLabel=`来源：${selectedSource==='all'?'全部':selectedSource}；级别：${selectedLevel==='all'?'全部':selectedLevel}；${searchQuery.trim()?'已应用搜索（原词不交付）':'未搜索'}`;
    exportOpen=true;exportBusy=true;exportPreview=null;exportMessage=null;
    try {
      const request=fixedLogSelection([...selected],selectedSource,selectedLevel,searchQuery,selected.length===1?false:hasMore);
      const prepared=await previewLogExport(request);
      if(disposed||generation!==exportGeneration||!exportOpen){void discardLogExport(prepared.planId).catch(()=>{});return;}
      exportPreview=prepared;
    } catch(cause) {
      if(!disposed&&generation===exportGeneration)exportMessage=getAppErrorMessage(cause,'脱敏预览失败，筛选与列表保留');
    } finally {if(!disposed&&generation===exportGeneration)exportBusy=false;}
  }
  async function copyLog(log: LogEntry): Promise<void> {
    if (!desktopMode) {
      await prepareExport([log]);
      return;
    }
    await copyRawLogsSelection(
      [log],
      false,
      () => `已复制日志 #${log.id}（原始正文与字段）`,
    );
  }
  async function copyRawLogsSelection(
    selected: LogEntry[],
    partial: boolean,
    message: (receipt: RawLogReceipt) => string,
  ) {
    if (copyBusy || selected.length === 0) return;
    copyBusy = true;
    try {
      const request = fixedLogSelection(
        selected,
        selectedSource,
        selectedLevel,
        searchQuery,
        partial,
      );
      const receipt = await copyRawLogs(request);
      if (disposed) return;
      if (receipt.status !== 'copied') {
        throw new Error('复制结果未确认，请检查系统剪贴板');
      }
      showFeedback('success', message(receipt));
    } catch (cause) {
      if (!disposed) {
        showFeedback('error', getAppErrorMessage(cause, '复制原始日志失败；筛选与列表保持不变'));
      }
    } finally {
      if (!disposed) copyBusy = false;
    }
  }
  async function copyVisibleLogs(): Promise<void> {
    if (visibleLogs.length === 0) return;
    if (!desktopMode) {
      await prepareExport(visibleLogs);
      return;
    }
    await copyRawLogsSelection(
      visibleLogs,
      hasMore,
      (receipt) =>
        `已复制 ${receipt.count} 条原始日志（含正文与字段）${receipt.partial ? '；仅当前已加载部分' : ''}`,
    );
  }
  async function openSanitizedExport(): Promise<void> {
    if (visibleLogs.length === 0 || exportBusy) return;
    await prepareExport(visibleLogs);
  }
  function openRawSave() {
    if (visibleLogs.length === 0 || rawSaveBusy) return;
    rawSaveMessage = null;
    rawSaveOpen = true;
  }
  function closeRawSave() {
    if (rawSaveBusy) return;
    rawSaveOpen = false;
    rawSaveMessage = null;
  }
  async function confirmRawSave(): Promise<void> {
    if (rawSaveBusy || visibleLogs.length === 0) return;
    rawSaveBusy = true;
    rawSaveMessage = null;
    try {
      const request = fixedLogSelection(
        visibleLogs,
        selectedSource,
        selectedLevel,
        searchQuery,
        hasMore,
      );
      const receipt = await saveRawLogs(request);
      if (disposed) return;
      if (receipt.status === 'cancelled') {
        rawSaveMessage = '已取消保存，未写入文件；筛选与列表保持不变。';
        return;
      }
      if (receipt.status !== 'saved') {
        throw new Error('保存结果未确认，请检查目标文件');
      }
      rawSaveOpen = false;
      showFeedback(
        'success',
        `已保存 ${receipt.count} 条原始日志到本机${receipt.partial ? '（仅当前已加载部分）' : ''}`,
      );
    } catch (cause) {
      if (!disposed) {
        rawSaveMessage = getAppErrorMessage(
          cause,
          '保存原始日志失败，未写入文件；筛选与列表保持不变',
        );
      }
    } finally {
      if (!disposed) rawSaveBusy = false;
    }
  }
  function closeExport() {
    exportOpen=false;exportGeneration++;
    const fixed=exportPreview;exportPreview=null;
    if(fixed)void discardLogExport(fixed.planId).catch(()=>{});
  }
  async function deliverExport(delivery:'copy'|'save'|'share') {
    const fixed=exportPreview;if(!fixed||exportBusy)return;
    exportBusy=true;exportPreview=null;exportMessage=null;
    try {
      const receipt=await deliverLogExport(fixed.planId,delivery);
      if(disposed)return;
      exportMessage=receipt.status==='copied'?'脱敏日志已复制；原始正文和任意字段未交付':receipt.document?documentReceiptMessage(receipt.document):'系统结果未确认；不会自动重试';
      if(receipt.status==='copied'||receipt.document?.status==='saved'||receipt.document?.status==='share-accepted')showFeedback('success',exportMessage);
      else if(receipt.document?.status==='failed'||receipt.document?.status==='result-unknown')showFeedback('error',exportMessage);
    }catch(cause){if(!disposed)exportMessage=getAppErrorMessage(cause,'交付结果未确认；原筛选与列表保留，不自动重试');}
    finally{if(!disposed)exportBusy=false;}
  }

  function toggleLiveUpdates() {
    liveUpdates = !liveUpdates;
    if (liveUpdates) {
      pendingSignals = 0;
      void refreshLogs({ forceFollow: followLatest });
    }
  }

  function jumpToLatest() {
    followLatest = true;
    unseenCount = 0;
    shouldScrollToLatest = true;
    scrollToLatest();
  }

  function scrollToLatest() {
    if (!logBodyEl || !followLatest || !shouldScrollToLatest) return;
    requestAnimationFrame(() => {
      if (disposed || !logBodyEl) return;
      logBodyEl.scrollTop = 0;
      shouldScrollToLatest = false;
      unseenCount = 0;
    });
  }

  function measureRow(node: HTMLElement, id: number) {
    if (!rowObserver) rowObserver = new ResizeObserver(entries => {
      for (const entry of entries) {
        const key = rowIds.get(entry.target);
        const height = entry.borderBoxSize?.[0]?.blockSize ?? entry.target.getBoundingClientRect().height;
        if (key !== undefined && height > 0) pendingMeasurements.set(key, height);
      }
      // Updating the virtual window inside ResizeObserver itself can resize
      // another observed row in the same delivery and trigger a WebView loop.
      if (!measurementFrame) measurementFrame = requestAnimationFrame(() => {
        measurementFrame = 0;
        if (disposed) return;
        const next = new Map(rowHeights);
        let changed = false;
        for (const [id, height] of pendingMeasurements) {
          if (Math.abs((next.get(id) ?? 36) - height) > .5) {
            next.set(id, height); changed = true;
          }
        }
        pendingMeasurements.clear();
        if (changed) {
          const anchor = captureScrollAnchor();
          rowHeights = next;
          if (anchor) void tick().then(() => {
            if (disposed || !logBodyEl || followLatest) return;
            const index = visibleLogs.findIndex(log => log.id === anchor.id);
            if (index >= 0) {
              logBodyEl.scrollTop = windowed.offsets[index] + anchor.offset;
              viewportTop = logBodyEl.scrollTop;
            }
          });
        }
      });
    });
    rowIds.set(node, id);
    rowObserver.observe(node);
    return { destroy() { rowObserver?.unobserve(node); rowIds.delete(node); } };
  }

  function handleLogScroll(event: Event) {
    const target = event.currentTarget as HTMLDivElement;
    viewportTop = target.scrollTop;
    const atLatest = target.scrollTop <= 24;
    if (atLatest) {
      unseenCount = 0;
      followLatest = true;
    } else if (event.isTrusted && followLatest) {
      followLatest = false;
    }
  }

  function toggleExpanded(logId: number) {
    expandedLogId = expandedLogId === logId ? null : logId;
  }

  onMount(() => {
    void getNativeDocumentCapabilities().then(value=>{
      if(!disposed){
        nativeDelivery=value.available;
        platform=value.platform==='desktop'?'desktop':'mobile';
      }
    }).catch(()=>{if(!disposed)platform='desktop';});
    const handleKeydown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLocaleLowerCase() === 'f') {
        event.preventDefault();
        searchEl?.focus();
        searchEl?.select();
      } else if (event.key === 'Escape' && document.activeElement === searchEl) {
        searchQuery = '';
        searchEl?.blur();
      }
    };
    const refreshWhenVisible = () => { if (liveUpdates) void refreshLogsInBackground(); };
    document.addEventListener('visibilitychange', refreshWhenVisible);
    window.addEventListener('keydown', handleKeydown);

    return () => {
      disposed = true;
      closeExport();
      refreshGate.reset();
      rowObserver?.disconnect();
      rowIds.clear();
      pendingMeasurements.clear();
      if (measurementFrame) cancelAnimationFrame(measurementFrame);
      if (signalTimer) clearTimeout(signalTimer);
      document.removeEventListener('visibilitychange', refreshWhenVisible);
      window.removeEventListener('keydown', handleKeydown);
      if (feedbackTimer) clearTimeout(feedbackTimer);
      if (clearArmTimer) clearTimeout(clearArmTimer);
    };
  });

  $effect(() => {
    const source = selectedSource;
    const level = selectedLevel;
    void source;
    void level;

    untrack(() => {
      const generation = refreshGate.reset();
      queryGeneration = generation;
      loading = true;
      loadingMore = false;
      logs = [];
      rowHeights = new Map();
      viewportTop = 0;
      followLatest = true;
      hasMore = false;
      unseenCount = 0;
      expandedLogId = null;
      void refreshLogs({ replace: true, generation, forceFollow: true });
    });
  });

  $effect(() => {
    if (!liveUpdates) return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === 'hidden') return;
      void refreshLogsInBackground();
    }, 3_000);
    const onVisibility = () => {
      if (document.visibilityState !== 'hidden' && liveUpdates) {
        void refreshLogsInBackground();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);

    return () => {
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  });

  $effect(() => {
    const tick = coreEvents.logTick;
    if (tick <= 0 || tick === lastLogTick) return;
    const isNewSignal = lastLogTick >= 0;
    lastLogTick = tick;
    if (liveUpdates) {
      if (!signalTimer) signalTimer = setTimeout(() => {
        signalTimer = null;
        if (liveUpdates) void refreshLogsInBackground();
      }, 1_000);
    } else if (isNewSignal) {
      pendingSignals += 1;
    }
  });

  $effect(() => {
    void wrapMessages;
    void viewportWidth;
    rowHeights = new Map();
  });

  $effect(() => {
    void normalizedSearch;
    if (logBodyEl) logBodyEl.scrollTop = 0;
    viewportTop = 0;
  });

  $effect(() => {
    void visibleLogs.length;
    scrollToLatest();
  });
</script>

<section class="log-panel" aria-label="运行日志">
  <header class="log-heading">
    <div class="heading-copy">
      <div class="title-line">
        <span class="log-title">运行日志</span>
        <span class="live-status" class:paused={!liveUpdates}>
          <span class="live-dot"></span>
          {liveUpdates ? '实时' : '已暂停'}
          {#if !liveUpdates && pendingSignals > 0}
            <span class="pending-count">{pendingSignals > 99 ? '99+' : pendingSignals}</span>
          {/if}
        </span>
      </div>
      <div class="level-summary" aria-label="已加载日志摘要">
        <span>{logs.length}{hasMore ? '+' : ''} 条</span>
        {#if errorCount > 0}<span class="summary-error">{errorCount} 错误</span>{/if}
        {#if warningCount > 0}<span class="summary-warning">{warningCount} 警告</span>{/if}
      </div>
    </div>

    <div class="heading-actions">
      <div class="copy-feedback" class:error={copyFeedback?.tone === 'error'} aria-live="polite">
        {#if copyFeedback}
          {#if copyFeedback.tone === 'success'}<Check class="h-3.5 w-3.5" />{:else}<CircleAlert class="h-3.5 w-3.5" />{/if}
          <span>{copyFeedback.message}</span>
        {/if}
      </div>

      <Button variant="ghost" size="icon-sm"
        type="button"
        class="max-[900px]:px-2"
        onclick={() => void refreshLogs({ forceFollow: followLatest })}
        disabled={refreshing}
        title="立即刷新"
        aria-label="立即刷新"
      >
        <RefreshCw class={`h-3.5 w-3.5 ${refreshing ? 'spin' : ''}`} />
      </Button>

      <Button variant="outline" size="sm"
        type="button"
        class="max-[900px]:px-2"
        aria-pressed={!liveUpdates}
        onclick={toggleLiveUpdates}
        title={liveUpdates ? '暂停实时刷新' : '恢复实时刷新'}
      >
        {#if liveUpdates}<Pause class="h-3.5 w-3.5" />{:else}<Play class="h-3.5 w-3.5" />{/if}
        <span class="action-label">{liveUpdates ? '暂停' : '继续'}</span>
      </Button>

      <Button variant="outline" size="sm"
        type="button"
        class="max-[900px]:px-2"
        aria-pressed={followLatest}
        onclick={jumpToLatest}
        title="回到最新日志并保持跟随"
      >
        <ChevronDown class="h-3.5 w-3.5" />
        <span class="action-label">跟随</span>
        {#if unseenCount > 0}<span class="unseen-count">{unseenCount > 99 ? '99+' : unseenCount}</span>{/if}
      </Button>

      <Button variant="ghost" size="icon-sm"
        type="button"
        class="max-[900px]:px-2"

        onclick={() => wrapMessages = !wrapMessages}
        title={wrapMessages ? '关闭长文本换行' : '开启长文本换行'}
        aria-label={wrapMessages ? '关闭长文本换行' : '开启长文本换行'}
        aria-pressed={wrapMessages}
      >
        <WrapText class="h-3.5 w-3.5" />
      </Button>

      {#if desktopMode}
        <Button variant="ghost" size="icon-sm"
          type="button"
          class="max-[900px]:px-2"
          onclick={copyLastError}
          disabled={errorCount === 0 || copyBusy}
          title="复制最近错误（原始正文与字段，仅本机）"
          aria-label="复制最近错误"
        >
          <CircleAlert class="h-3.5 w-3.5" />
        </Button>

        <Button
          variant="outline"
          size="icon-sm"
          type="button"
          class="max-[900px]:px-2"
          onclick={() => void copyVisibleLogs()}
          disabled={visibleLogs.length === 0 || copyBusy}
          aria-label="复制筛选结果"
          title="复制当前筛选结果中的原始日志（含实际正文与结构化字段）"
        >
          <Copy class="h-3.5 w-3.5" />
        </Button>

        <Button
          variant="outline"
          size="icon-sm"
          type="button"
          class="max-[900px]:px-2"
          onclick={openRawSave}
          disabled={visibleLogs.length === 0 || rawSaveBusy}
          aria-label="保存日志"
          title="将当前筛选结果中的原始日志保存到本机"
        >
          <Download class="h-3.5 w-3.5" />
        </Button>

        <Button
          variant="outline"
          size="icon-sm"
          type="button"
          class="max-[900px]:px-2"
          onclick={() => void openSanitizedExport()}
          disabled={visibleLogs.length === 0 || exportBusy}
          aria-label="脱敏导出"
          title="脱敏导出（适合对外分享，省略原始正文与任意字段）"
        >
          <Shield class="h-3.5 w-3.5" />
        </Button>
      {:else}
        <Button variant="ghost" size="icon-sm"
          type="button"
          class="max-[900px]:px-2"
          onclick={copyLastError}
          disabled={errorCount === 0}
          title="复制最新错误"
          aria-label="复制最新错误"
        >
          <CircleAlert class="h-3.5 w-3.5" />
        </Button>

        <Button
          variant="outline"
          size="icon-sm"
          onclick={copyVisibleLogs}
          disabled={visibleLogs.length === 0}
          aria-label="脱敏复制 / 导出"
          title="脱敏复制 / 导出当前筛选日志"
        >
          <Copy class="h-3.5 w-3.5" />
        </Button>
      {/if}

      <Button variant="destructive" size="sm"
        type="button"
        class="max-[900px]:px-2"

        onclick={armClear}
        disabled={clearing}
        title={clearArmed ? '再次点击确认清空日志' : '清空日志'}
      >
        <Trash2 class="h-3.5 w-3.5" />
        {#if clearing}<span>清空中</span>{:else if clearArmed}<span>确认清空</span>{/if}
      </Button>
    </div>
  </header>

  <div class="log-filters">
    <SegmentedControl.Root
      value={selectedSource}
      onValueChange={(value) => selectedSource = value as LogSource | 'all'}
      aria-label="日志来源"
    >
      {#each sources as source}
        <SegmentedControl.Item value={source.value}>
          {source.label}
        </SegmentedControl.Item>
      {/each}
    </SegmentedControl.Root>

    <SegmentedControl.Root
      value={selectedLevel}
      onValueChange={(value) => selectedLevel = value as LogLevel | 'all'}
      aria-label="日志级别"
    >
      {#each levels as level}
        <SegmentedControl.Item
          value={level.value}
          title={level.title}
        >
          {level.label}
        </SegmentedControl.Item>
      {/each}
    </SegmentedControl.Root>

    <label class="search-wrap">
      <Search class="search-icon h-3.5 w-3.5" />
      <Input class="w-full pl-8 pr-8"
        bind:ref={searchEl}
        value={searchQuery}
        oninput={(event) => searchQuery = event.currentTarget.value}
        placeholder="搜索日志（Ctrl+F）"
        aria-label="搜索已加载日志"
      />
      {#if searchQuery}
        <Button variant="ghost" size="icon-sm" type="button" class="absolute right-0.5 top-1/2 -translate-y-1/2" onclick={() => searchQuery = ''} title="清除搜索" aria-label="清除搜索">
          <X class="h-3 w-3" />
        </Button>
      {/if}
    </label>

    <span class="result-count">
      {#if normalizedSearch}{visibleLogs.length} / {/if}{orderedLogs.length}{hasMore ? '+' : ''}
    </span>
  </div>

  {#if loadError}
    <div class="load-error" role="alert">
      <CircleAlert class="h-3.5 w-3.5" />
      <span>日志读取失败：{loadError}</span>
      <Button variant="outline" size="sm"  type="button" onclick={() => void refreshLogs({ forceFollow: false })}>重试</Button>
    </div>
  {/if}

  <div
    class="log-body"
    class:wrap={wrapMessages}
    bind:this={logBodyEl}
    bind:clientHeight={viewportHeight}
    bind:clientWidth={viewportWidth}
    onscroll={handleLogScroll}
  >
    {#if loading && visibleLogs.length === 0}
      <div class="log-empty">
        <RefreshCw class="h-4 w-4 spin" />
        <span>正在加载日志...</span>
      </div>
    {:else if visibleLogs.length === 0}
      <div class="log-empty">
        <Search class="h-5 w-5" />
        <span>{normalizedSearch ? '当前已加载日志中没有匹配项' : '当前筛选条件下暂无日志'}</span>
        <div class="empty-actions">
          {#if normalizedSearch}
            <Button variant="outline" size="sm"  type="button" onclick={() => searchQuery = ''}>清除搜索</Button>
          {/if}
          {#if hasMore}
            <Button variant="outline" size="sm"  type="button" onclick={loadMoreLogs} disabled={loadingMore}>
              {loadingMore ? '加载中...' : '继续加载更早日志'}
            </Button>
          {/if}
        </div>
      </div>
    {:else}
      <div aria-hidden="true" style:height={`${windowed.top}px`}></div>
      {#each renderedLogs as log (log.id)}
        <article
          class="log-row level-{log.level}"
          data-log-id={log.id}
          class:expanded={expandedLogId === log.id}
          use:measureRow={log.id}
        >
          <button data-slot="surface-button"
            type="button"
            class="log-summary"
            onclick={() => toggleExpanded(log.id)}
            aria-expanded={expandedLogId === log.id}
          >
            <ChevronDown class={`row-chevron h-3 w-3 ${expandedLogId === log.id ? 'open' : ''}`} />
            <span class="log-meta">
              <time class="log-time" datetime={new Date(log.occurredAtUnixMs).toISOString()} title={formatFullTime(log.occurredAtUnixMs)}>{formatTime(log.occurredAtUnixMs)}</time>
              <span class="log-source {log.source}">{log.source === 'app' ? '应用' : log.source === 'core' ? '内核' : '插件'}</span>
              <span class="log-level {log.level}">{levelLabel(log.level)}</span>
            </span>
            <span class="log-content">
              <span class="log-message">{logHeadline(log)}</span>
              {#if logContext(log).length}
                <span class="log-context">
                  {#each logContext(log) as context}<span title={context}>{context}</span>{/each}
                </span>
              {/if}
            </span>
          </button>

          <Button variant="ghost" size="icon-xs"
            type="button"
            class="log-copy shrink-0"
            onclick={() => void copyLog(log)}
            title={`复制日志 #${log.id}`}
            aria-label={`复制日志 #${log.id}`}
          >
            <Copy class="h-3.5 w-3.5" />
          </Button>

          {#if expandedLogId === log.id}
            <div class="log-details">
              <div class="detail-meta">
                <span><strong>ID</strong> {log.id}</span>
                <span><strong>完整时间</strong> {formatFullTime(log.occurredAtUnixMs)}</span>
                <span><strong>来源</strong> {log.source}</span>
                <span><strong>级别</strong> {log.level}</span>
              </div>
              <div class="detail-message">{displayMessage(log)}</div>
              <pre>{formattedFields(log)}</pre>
            </div>
          {/if}
        </article>
      {/each}
      <div aria-hidden="true" style:height={`${windowed.bottom}px`}></div>

      {#if hasMore}
        <div class="log-more">
          <Button variant="outline" size="sm" type="button" class="self-center" onclick={loadMoreLogs} disabled={loadingMore}>
            {#if loadingMore}<RefreshCw class="h-3.5 w-3.5 spin" />{/if}
            <span>{loadingMore ? '加载中...' : '加载更早日志'}</span>
          </Button>
        </div>
      {/if}
    {/if}
  </div>
</section>

<Dialog.Root open={exportOpen} onOpenChange={value=>{if(!exportBusy&&!value)closeExport();}}>
  <Dialog.Content>
    <Dialog.Header><Dialog.Title>固定脱敏日志范围</Dialog.Title><Dialog.Description>脱敏导出适合对外分享：只交付打开面板时选中的实际日志编号、时间、来源和级别，不包含搜索词、原日志正文、附加字段或调试数据；只有已知安全事件会重新生成固定说明，无法识别的日志仅省略正文。列表和筛选保持不变。</Dialog.Description></Dialog.Header>
    <Dialog.Body>
    {#if exportBusy}<p role="status">正在准备脱敏日志…</p>{/if}
    {#if exportPreview}<article aria-label="固定脱敏日志预览"><p>{exportRangeLabel}</p><p>{exportPreview.count} 条日志，{exportPreview.bytes} 字节；已识别事件 {exportPreview.classifiedCount} 条，无法识别正文省略 {exportPreview.unclassifiedCount} 条。</p><p>{exportPreview.partial?'仅当前已加载的筛选结果；更早日志未包含。':'固定当前选择，不包含随后新增日志。'}五分钟内有效，最多2000条 / 2MiB；配置或实例变化须重新预览。</p><p>历史可能来自其他实例；不是当前内核或 VPN 健康证明。</p></article>{/if}
    {#if exportMessage}<p role="status">{exportMessage}</p>{/if}
    {#if desktopMode}
      <p>脱敏导出不会携带原日志正文、附加字段、调试数据或搜索词；未识别为已知安全事件时仅保留日志编号、时间、来源和级别。需要原日志排障时请使用「复制日志」或「保存日志」。</p>
    {:else if !nativeDelivery}
      <p>这台设备暂时无法调用系统保存或分享；仍可复制脱敏日志。</p>
    {/if}
    </Dialog.Body>
    <Dialog.Footer class="log-export-footer"><Button class="min-h-11" variant="outline" disabled={exportBusy} onclick={closeExport}>返回日志</Button><Button class="min-h-11" variant="outline" disabled={exportBusy||!exportPreview} onclick={()=>deliverExport('copy')}>复制脱敏日志</Button>{#if !desktopMode}<Button class="min-h-11" variant="outline" disabled={!nativeDelivery||exportBusy||!exportPreview} onclick={()=>deliverExport('share')}>分享脱敏日志</Button><Button class="min-h-11" disabled={!nativeDelivery||exportBusy||!exportPreview} onclick={()=>deliverExport('save')}>保存脱敏日志</Button>{/if}</Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={rawSaveOpen} onOpenChange={value=>{if(!rawSaveBusy&&!value)closeRawSave();}}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>保存原始日志</Dialog.Title>
      <Dialog.Description>通过桌面系统文件对话框，将当前筛选结果的原始日志保存为 JSON 文件，保留时间、来源、级别、ID、实际正文和结构化字段。</Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      <p>{rawSaveScopeLabel}</p>
      {#if hasMore}<p role="status">仅保存当前已加载的筛选结果；更早的日志未包含，可先在日志页加载更早日志后重试。</p>{/if}
      <p>文件包含原始日志正文、结构化字段及可能的敏感信息，只会写入你选择的本地路径，不会上传或自动分享；对外分享请改用「脱敏导出」。</p>
      {#if rawSaveMessage}<p role="status">{rawSaveMessage}</p>{/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button variant="outline" disabled={rawSaveBusy} onclick={closeRawSave}>取消</Button>
      <Button disabled={rawSaveBusy||visibleLogs.length===0} onclick={() => void confirmRawSave()}>{rawSaveBusy?'等待系统保存…':'选择保存位置并保存'}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  :global(.log-export-footer) { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); min-width:0; }
  :global(.log-export-footer button) { min-height:44px; max-width:100%; height:auto; white-space:normal; }
  .log-panel {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
  }

  .log-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 9px 11px;
    border-bottom: 1px solid var(--border);
    background: color-mix(in srgb, var(--card) 92%, var(--muted));
    flex-shrink: 0;
  }

  .heading-copy,
  .title-line,
  .level-summary,
  .heading-actions,
  .copy-feedback {
    display: flex;
    align-items: center;
  }

  .heading-copy {
    min-width: 118px;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
  }

  .title-line { gap: 8px; }

  .log-title {
    color: var(--foreground);
    font-size: 13px;
    font-weight: 650;
  }

  .live-status {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 19px;
    padding: 0 6px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--success) 12%, transparent);
    color: var(--success);
    font-size: 10.5px;
    font-weight: 600;
  }

  .live-status.paused {
    background: color-mix(in srgb, var(--warning) 12%, transparent);
    color: var(--warning);
  }

  .live-dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: currentColor;
    box-shadow: 0 0 0 2px color-mix(in srgb, currentColor 16%, transparent);
  }

  .pending-count,
  .unseen-count {
    min-width: 16px;
    height: 16px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 0 4px;
    border-radius: 999px;
    background: currentColor;
    color: var(--card);
    font-size: 9px;
    font-variant-numeric: tabular-nums;
  }

  .level-summary {
    gap: 7px;
    color: var(--muted-foreground);
    font-size: 10px;
    font-variant-numeric: tabular-nums;
  }

  .summary-error { color: var(--destructive); }
  .summary-warning { color: var(--warning); }

  .heading-actions {
    justify-content: flex-end;
    gap: 5px;
    min-width: 0;
    flex-wrap: wrap;
  }

  .copy-feedback {
    justify-content: flex-end;
    gap: 5px;
    min-width: 0;
    max-width: 230px;
    color: var(--success);
    font-size: 11px;
    white-space: nowrap;
  }

  .copy-feedback.error { color: var(--destructive); }
  .copy-feedback span { overflow: hidden; text-overflow: ellipsis; }

  .log-filters {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
    border-bottom: 1px solid var(--border);
    background: var(--card);
    flex-shrink: 0;
  }

  .search-wrap {
    position: relative;
    min-width: 150px;
    max-width: 360px;
    flex: 1;
    display: flex;
    align-items: center;
  }

  :global(.search-icon) {
    position: absolute;
    left: 9px;
    color: var(--muted-foreground);
    opacity: 0.55;
    pointer-events: none;
  }

  .result-count {
    min-width: 38px;
    color: var(--muted-foreground);
    font-family: var(--font-mono);
    font-size: 10.5px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .load-error {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 7px 10px;
    border-bottom: 1px solid color-mix(in srgb, var(--destructive) 20%, var(--border));
    background: color-mix(in srgb, var(--destructive) 7%, transparent);
    color: var(--destructive);
    font-size: 10.5px;
    flex-shrink: 0;
  }

  .load-error span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .load-error button {
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    font-weight: 700;
    cursor: pointer;
  }

  .log-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 7px;
    background: color-mix(in srgb, var(--card) 97%, var(--muted));
    font-family: var(--font-sans, sans-serif);
    overflow-anchor: none;
  }

  .log-empty {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--muted-foreground);
    font-family: var(--font-sans, sans-serif);
    font-size: 11.5px;
  }

  .log-empty button {
    border: 0;
    background: transparent;
    color: var(--primary);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
  }

  .empty-actions {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .log-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 28px;
    border-bottom: 1px solid color-mix(in srgb, var(--border) 55%, transparent);
    border-radius: 5px;
    transition: background 0.1s ease;
  }

  .log-row:last-of-type { border-bottom-color: transparent; }
  .log-row:hover, .log-row.expanded { background: var(--muted); }
  .log-row.level-error {
    background: color-mix(in srgb, var(--destructive) 6%, transparent);
  }
  .log-row.level-warn {
    background: color-mix(in srgb, var(--warning) 6%, transparent);
  }

  .log-summary {
    min-width: 0;
    display: grid;
    grid-template-columns: 12px 202px minmax(0, 1fr);
    align-items: start;
    gap: 12px;
    padding: 10px 6px 10px 8px;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  :global(.row-chevron) {
    margin-top: 3px;
    color: var(--muted-foreground);
    opacity: 0.4;
    transform: rotate(-90deg);
    transition: transform 0.12s ease, opacity 0.12s ease;
  }
  :global(.row-chevron.open) { transform: rotate(0); opacity: 0.8; }
  .log-row:hover :global(.row-chevron) { opacity: 0.8; }
  :global(.log-copy) { margin-top: 6px; opacity: 0.45; }
  .log-row:hover :global(.log-copy), .log-row:focus-within :global(.log-copy) { opacity: 1; }

  .log-meta { display: flex; align-items: center; gap: 8px; min-width: 0; height: 18px; }
  .log-time {
    color: var(--muted-foreground);
    font-family: var(--font-mono, monospace);
    font-size: 10px;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .log-source { color: var(--muted-foreground); font-size: 10px; white-space: nowrap; }
  .log-level {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 18px;
    padding: 0 4px;
    border-radius: 4px;
    font-size: 9px;
    white-space: nowrap;
    color: var(--muted-foreground);
    background: color-mix(in srgb, var(--muted) 65%, transparent);
  }
  .log-level.error { color: light-dark(#b91c1c, #fca5a5); background: color-mix(in srgb, #ef4444 11%, transparent); }
  .log-level.warn { color: light-dark(#b45309, #fcd34d); background: color-mix(in srgb, #f59e0b 11%, transparent); }
  .log-content { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .log-message {
    min-width: 0;
    color: var(--foreground);
    font-size: 12px;
    line-height: 18px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .wrap .log-message {
    white-space: normal;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  .log-context { display: flex; align-items: center; gap: 10px; min-width: 0; color: var(--muted-foreground); font-size: 10.5px; line-height: 16px; }
  .log-context span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .log-context span + span { border-left: 1px solid var(--border); padding-left: 10px; }
  .log-context span:first-child { flex: 0 1 auto; }
  .log-context span:last-child { flex: 0 1 auto; }

  .log-details {
    grid-column: 1 / -1;
    display: flex;
    flex-direction: column;
    gap: 7px;
    margin: 0 7px 7px 22px;
    padding: 9px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--card);
  }

  .detail-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }

  .detail-meta span {
    padding: 2px 6px;
    border-radius: 4px;
    background: var(--muted);
    color: var(--muted-foreground);
    font-size: 9.5px;
  }

  .detail-meta strong { color: var(--foreground); font-weight: 650; }

  .detail-message {
    color: var(--foreground);
    font-size: 11px;
    line-height: 1.55;
    overflow-wrap: anywhere;
  }

  .log-details pre {
    max-height: 240px;
    margin: 0;
    padding: 8px;
    overflow: auto;
    border-radius: 5px;
    background: color-mix(in srgb, var(--muted) 72%, var(--card));
    color: var(--foreground);
    font-family: var(--font-mono, monospace);
    font-size: 10px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .log-more {
    display: flex;
    justify-content: center;
    padding: 11px 0 4px;
  }

  :global(.spin) { animation: spin 0.8s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }

  @media (max-width: 820px) {
    .log-heading { align-items: flex-start; }
    .heading-actions { flex: 1; }
    .copy-feedback { flex: 1 1 100%; max-width: none; min-height: 0; }
    .action-label { display: none; }

  }

  @media (max-width: 680px) {
    .log-heading { flex-direction: column; }
    .heading-copy { width: 100%; flex-direction: row; justify-content: space-between; align-items: center; }
    .heading-actions { width: 100%; justify-content: flex-start; }
    .log-filters { flex-wrap: wrap; }
    .search-wrap { order: 3; flex-basis: calc(100% - 48px); max-width: none; }
    .log-summary { grid-template-columns: 12px minmax(0, 1fr); gap: 4px 8px; }
    :global(.row-chevron) { grid-row: 1 / 3; }
    .log-content { grid-column: 2; }
    .log-meta { height: 16px; }
    .log-time { font-size: 9.5px; }
  }
</style>
